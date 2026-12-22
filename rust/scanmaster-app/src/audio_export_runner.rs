//! Shared audio-rendering pipeline for "Save as Audio" and "Batch Convert
//! Audio" - real port covering the gaps found against C#'s `AudioExporter`/
//! `AudioExportSupport` (user-reported: "the save as audio and batch
//! convert audio is not fully implemented... does not follow the pattern
//! of the C# application"). Both `main.rs`'s `do_save_as_audio` and
//! `dialogs::batch_audio`'s conversion loop call `render_document_to_audio`
//! so they share exactly one rendering/encoding/progress/cancel code path,
//! instead of `batch_audio.rs` reimplementing its own thinner one-shot
//! flattened-text version (the real divergence this session's diagnosis
//! found).
//!
//! What this closes, concretely:
//! - **Engine/voice/rate/volume/bitrate are real settings now**, not a
//!   silent read of whatever `prefs.speech_engine` happens to be. All five
//!   engines (SAPI5/WinRT/Piper/Kokoro/Supertonic) are wired for export,
//!   not just SAPI5/WinRT.
//! - **Real priority-driven parallel chapter rendering**
//!   (`degree_for_priority`), with Piper/Kokoro/Supertonic sharing exactly
//!   ONE locked `LoadedNeural` instance regardless of degree - the same
//!   OOM-avoidance design C#'s own `AudioExporter` doc comment describes
//!   for those three engines specifically (loading multiple ONNX sessions
//!   per worker thread is what runs a modest machine out of memory, not a
//!   guess).
//! - **Bounded memory**: each chapter is rendered and written to its own
//!   temp WAV file as soon as it's ready, never held in one big in-memory
//!   buffer alongside every other chapter. Single-file output modes then
//!   use ffmpeg's own `-f concat` demuxer to encode straight from those
//!   temp files (falls back to the old full-in-memory concatenation only
//!   if ffmpeg genuinely isn't available - a real, but rare, degraded
//!   path, not the common case).
//! - **Per-style speech-profile settings** for every engine
//!   (`RenderContext::block_style`), the same `ElementSpeechStyle`
//!   lookup-by-`Block::style` logic `speech_manager::build_styled_blocks`
//!   already uses for live reading - applied here directly against each
//!   block's own DOM style name, no live RichEdit access needed.
//! - **Real title/author metadata** flows into both the per-chapter and
//!   final ffmpeg `-metadata` tags and the chapter-marker file, instead of
//!   being hardcoded to `None`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use scanmaster_core::audio_export::{
    block_text, plan_chapters, plan_chapters_by_page_count, silence, single_chapter, write_wav,
    AudioChapter, AudioExportPriority, AudioFormat, AudioSplitMode,
};
use scanmaster_core::dom::{Block, Document};
use scanmaster_core::export_parts::PartStore;

/// Fixed rendering settings for one export/batch run - built from
/// `dialogs::audio_export::AudioExportChoice`, kept as a separate,
/// `Clone`-able struct here so a batch run can build it once and reuse it
/// across every queued file without the runner depending on the dialog
/// module's own show/hide lifecycle.
#[derive(Clone)]
pub(crate) struct AudioRenderSettings {
    pub format: AudioFormat,
    pub split_mode: AudioSplitMode,
    pub heading_level: i32,
    pub pages_per_file: i32,
    pub engine: String,
    pub voice_id: Option<String>,
    pub rate: i32,
    pub volume: i32,
    pub bitrate: String,
    pub priority: AudioExportPriority,
    pub use_per_style: bool,
    /// The speech profile driving effects and (with `use_per_style`)
    /// per-element voice/rate overrides - `None` for "(Custom)", meaning
    /// neither applies. See `AudioExportChoice::profile_id`'s own doc
    /// comment.
    pub profile_id: Option<i64>,
}

impl From<&crate::dialogs::audio_export::AudioExportChoice> for AudioRenderSettings {
    fn from(c: &crate::dialogs::audio_export::AudioExportChoice) -> Self {
        Self {
            format: c.format,
            split_mode: c.split_mode,
            heading_level: c.heading_level,
            pages_per_file: c.pages_per_file,
            engine: c.engine.clone(),
            voice_id: c.voice_id.clone(),
            rate: c.rate,
            volume: c.volume,
            bitrate: c.bitrate.clone(),
            priority: c.priority,
            use_per_style: c.use_per_style,
            profile_id: c.profile_id,
        }
    }
}

/// Where to write the result - single-path (single-file modes) or a
/// folder (separate-files modes), matching `do_save_as_audio`'s own
/// existing split on `AudioSplitMode`.
pub(crate) enum AudioOutputTarget {
    SingleFile(PathBuf),
    Folder(PathBuf),
}

/// Real, priority-driven parallel chapter-rendering degree - direct
/// equivalent of C#'s `PriorityTuning.Degree`, mapped against the real
/// logical core count (`std::thread::available_parallelism`) since this
/// port has no equivalent of C#'s own hardcoded tuning table to copy
/// verbatim.
fn degree_for_priority(priority: AudioExportPriority) -> usize {
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    match priority {
        AudioExportPriority::VeryLow => 1,
        AudioExportPriority::Low => (cores / 4).max(1),
        AudioExportPriority::Normal => (cores / 2).max(1),
        AudioExportPriority::High => cores.saturating_sub(1).max(1),
        AudioExportPriority::VeryHigh => cores,
    }
}

/// One block's own settings from the chosen profile's style settings
/// (Speech Settings > Document Elements), looked up by `Block::style` -
/// the same table `speech_manager::build_styled_blocks` uses for live
/// reading.
#[derive(Default, Clone)]
struct BlockStyle {
    voice_id: Option<String>,
    rate: Option<i32>,
    volume: Option<i32>,
    pause_before_ms: i32,
    pause_after_ms: i32,
    /// Where the voice sits between the speakers, -1.0 (left) to 1.0 (right); 0 = the profile's.
    pan: f32,
    /// The style's pitch, -10 to 10 (0 = the voice's own).
    pitch: i32,
}

/// Shared rendering state for one export run - one `RenderContext` is
/// built once and shared (via `&self`, no per-worker clone) across every
/// parallel chapter-rendering worker thread.
struct RenderContext {
    settings: AudioRenderSettings,
    home_dir: String,
    /// Piper/Kokoro/Supertonic share ONE loaded model across every worker
    /// thread, regardless of `Degree` - loading one per worker (Supertonic:
    /// four ONNX sessions) is what would exhaust memory on a modest
    /// machine. Keyed by voice for Piper only, whose voices are separate
    /// models; Kokoro and Supertonic switch voice within the one model.
    neural: Mutex<std::collections::HashMap<String, crate::speech_manager::LoadedNeural>>,
    /// The selected speech profile's id, if any (`AudioRenderSettings::profile_id`).
    profile_id: Option<i64>,
    /// The profile's style settings by style name, when "Use the profile's
    /// style settings" is ticked (empty otherwise) - for every engine. A
    /// style's voice is used only when it is one of the chosen engine's
    /// voices (`engine_voices`).
    styles: std::collections::HashMap<String, crate::preferences_db::ElementSpeechStyle>,
    engine_voices: std::collections::HashSet<String>,
    /// The profile's own effects, applied to every block whose style has
    /// none of its own (see `effects_for_block`). Pure post-synthesis DSP,
    /// so for any engine.
    profile_effects: scanmaster_core::audio_effects::VoiceEffectSettings,
    /// Preferences > Speech "Pause after sentence" / "Pause after
    /// paragraph", in ms, as live reading uses them.
    pause_sentence_ms: i32,
    pause_paragraph_ms: i32,
    /// The profile's own place between the speakers (the narrator's).
    profile_pan: f32,
    /// Whether the export is stereo: some voice (the profile's, or a style's) is not in the centre. Decided once
    /// for the whole export, so every chapter's file has the same channels.
    stereo: bool,
    /// The cloud provider when the engine is one (Preferences > Cloud TTS).
    cloud: Option<scanmaster_core::cloud_tts::CloudProvider>,
    /// Finished pieces, kept until the whole export works, so a stopped export
    /// carries on (`None` if there is nowhere to keep them).
    parts: Option<PartStore>,
    /// Everything but the text that changes how a piece sounds.
    sound: String,
    /// This export's pieces, removed once it has worked.
    part_keys: Mutex<Vec<String>>,
    /// How many pieces came from an earlier export that stopped.
    reused: AtomicUsize,
    /// Speech Settings > "Even out the loudness": each piece is brought to the same loudness before its volume.
    level: bool,
}

/// Raised when a change to ScanMaster makes pieces kept by an earlier version
/// wrong to use.
const PART_FORMAT: &str = "1";

/// How long the pieces of a stopped export are kept for it to be carried on.
const KEEP_PARTS_FOR: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

/// Where finished pieces are kept: on this computer's own disk, even for a
/// copy of ScanMaster run from a removable drive, which can go away.
fn parts_folder() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("sm_test_audio_parts");
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("ScanMaster")
        .join("audio-parts")
}

/// How many pieces the last export took from an earlier one.
#[cfg(test)]
static PARTS_REUSED: AtomicUsize = AtomicUsize::new(0);

/// How many finished pieces the last export that did not work left kept.
pub(crate) static PARTS_KEPT: AtomicUsize = AtomicUsize::new(0);

/// What to tell someone whose export stopped, if anything was kept.
pub(crate) fn kept_parts_note() -> &'static str {
    if PARTS_KEPT.load(Ordering::Relaxed) == 0 {
        ""
    } else {
        "\n\nThe audio already made is kept for 30 days. To carry on from there, export the same document again with the same voice and speed."
    }
}

impl RenderContext {
    fn new(settings: AudioRenderSettings) -> Self {
        let home_dir = crate::app_paths_for_dialogs()
            .map(|p| p.home_directory.to_string_lossy().into_owned())
            .unwrap_or_default();
        let db = crate::preferences_db_for_dialogs();
        let profile = settings.profile_id.and_then(|id| {
            db.as_ref()
                .and_then(|db| db.get_speech_profiles().ok())
                .and_then(|profiles| profiles.into_iter().find(|p| p.id == id))
        });
        let profile_effects = profile.as_ref().map(|p| p.effects).unwrap_or_default();
        let profile_pan = profile.as_ref().map_or(0.0, |p| p.pan);
        let styles: std::collections::HashMap<String, crate::preferences_db::ElementSpeechStyle> = match (settings.use_per_style, settings.profile_id, db.as_ref()) {
            (true, Some(id), Some(db)) => db
                .get_element_speech_styles(id)
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.element.clone(), e))
                .collect(),
            _ => Default::default(),
        };
        let engine_voices = if styles.is_empty() {
            Default::default()
        } else {
            crate::speech_manager::voices_for_engine(&settings.engine).into_iter().map(|(_, id)| id).collect()
        };
        let (pause_sentence_ms, pause_paragraph_ms) = crate::speech_manager::read_pause_prefs();
        let profile_id = settings.profile_id;
        let stereo = profile_pan != 0.0 || styles.values().any(|s| s.pan != 0.0);
        let cloud = crate::cloud_tts::provider_for_engine(&settings.engine);
        let parts = PartStore::new(parts_folder()).map_err(|e| scanmaster_core::logging::log_warn("AudioExport", &format!("Pieces cannot be kept for carrying on: {e}"))).ok();
        if let Some(parts) = &parts {
            parts.prune(KEEP_PARTS_FOR);
        }
        let mut pronunciations: Vec<String> = db.as_ref().and_then(|db| db.all_pronunciation_entries().ok()).unwrap_or_default().iter().map(|e| format!("{e:?}")).collect();
        pronunciations.sort();
        let sorted_styles: std::collections::BTreeMap<_, _> = styles.iter().collect();
        let level = crate::speech_manager::loudness_levelling_enabled();
        let sound = format!(
            "{PART_FORMAT}|{}|{:?}|{}|{}|{}|{profile_effects:?}|{pause_sentence_ms}|{pause_paragraph_ms}|{profile_pan}|{stereo}|{sorted_styles:?}|{pronunciations:?}|{cloud:?}|{level}",
            settings.engine, settings.voice_id, settings.rate, settings.volume, settings.profile_id.is_some(),
        );
        PARTS_KEPT.store(0, Ordering::Relaxed);
        Self {
            parts, sound, part_keys: Default::default(), reused: Default::default(),
            settings, home_dir, neural: Mutex::new(Default::default()), profile_id, styles, engine_voices,
            profile_effects, pause_sentence_ms, pause_paragraph_ms, profile_pan, stereo, cloud, level,
        }
    }

    /// What a piece of audio is kept under: its words, who says each, and
    /// how everything sounds.
    fn part_key(&self, chapter: &AudioChapter) -> String {
        let blocks: Vec<String> = chapter
            .blocks
            .iter()
            .map(|b| format!("{:?}|{:?}|{:?}|{:?}", b.block_kind, b.style, block_text(b), self.char_segments(b)))
            .collect();
        let mut inputs = vec![self.sound.as_str()];
        inputs.extend(blocks.iter().map(String::as_str));
        scanmaster_core::export_parts::key(&inputs)
    }

    /// One part's audio at `temp_wav`: kept from an earlier export that
    /// stopped, or rendered now and kept.
    fn render_part(&self, chapter: &AudioChapter, temp_wav: PathBuf, cancel: &AtomicBool) -> Result<RenderedChapter, String> {
        let key = self.parts.as_ref().map(|_| self.part_key(chapter));
        if let (Some(parts), Some(key)) = (&self.parts, &key) {
            self.part_keys.lock().unwrap().push(key.clone());
            if let Some(info) = parts.fetch(key, &temp_wav) {
                self.reused.fetch_add(1, Ordering::Relaxed);
                return Ok(RenderedChapter { title: chapter.title.clone(), temp_wav, duration_secs: info.duration_secs, sample_rate: info.sample_rate });
            }
        }
        let (samples, sample_rate, channels) = self.render_chapter(chapter, cancel)?;
        let duration_secs = samples.len() as f64 / (sample_rate.max(1) as f64 * channels as f64);
        // Not written over: it may be another name for a kept piece.
        let _ = std::fs::remove_file(&temp_wav);
        std::fs::write(&temp_wav, scanmaster_core::audio_export::write_wav_channels(&samples, sample_rate, channels)).map_err(|e| e.to_string())?;
        if let (Some(parts), Some(key)) = (&self.parts, &key) {
            if let Err(e) = parts.keep(key, &temp_wav) {
                scanmaster_core::logging::log_warn("AudioExport", &format!("A piece could not be kept for carrying on: {e}"));
            }
        }
        Ok(RenderedChapter { title: chapter.title.clone(), temp_wav, duration_secs, sample_rate })
    }

    /// The pieces go once the export has worked; otherwise they stay.
    fn finish_parts(&self, worked: bool) {
        let reused = self.reused.load(Ordering::Relaxed);
        #[cfg(test)]
        PARTS_REUSED.store(reused, Ordering::Relaxed);
        if reused > 0 {
            scanmaster_core::logging::log_info("AudioExport", &format!("{reused} part(s) came from an earlier export that stopped"));
        }
        let Some(parts) = &self.parts else { return };
        let keys = self.part_keys.lock().unwrap();
        if worked {
            parts.forget(keys.iter());
        } else {
            let kept = keys.iter().filter(|k| parts.has(k)).count();
            PARTS_KEPT.store(kept, Ordering::Relaxed);
            scanmaster_core::logging::log_info("AudioExport", &format!("{kept} finished part(s) kept to carry on from"));
        }
    }

    fn block_style(&self, block: &Block) -> BlockStyle {
        self.style_named(&block.style).unwrap_or_default()
    }

    /// The settings of the style called `name` (paragraph or character),
    /// if the profile has any for it.
    fn style_named(&self, name: &str) -> Option<BlockStyle> {
        let elem = self.styles.get(name)?;
        Some(BlockStyle {
            voice_id: Some(elem.voice_id.clone()).filter(|v| self.engine_voices.contains(v)),
            rate: Some(elem.rate).filter(|&r| r != 0),
            volume: Some(elem.volume).filter(|&v| v > 0),
            pause_before_ms: elem.pause_before_ms.max(0),
            pause_after_ms: elem.pause_after_ms.max(0),
            pan: elem.pan,
            pitch: elem.pitch,
        })
    }

    /// A block's text in stretches by character style (a speaker in a
    /// dialogue): (text, style name when the profile has settings for it).
    fn char_segments(&self, block: &Block) -> Vec<(String, Option<String>)> {
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        // A picture's description, in the Image Description element's voice.
        if block.block_kind == scanmaster_core::BlockType::Image {
            let style = Some(scanmaster_core::builtin_styles::IMAGE_DESCRIPTION.to_string()).filter(|n| self.styles.contains_key(n));
            return vec![(block_text(block), style)];
        }
        for run in block.runs.iter().filter(|r| r.note_ref.is_none()) {
            let style = run.char_style.clone().filter(|n| self.styles.contains_key(n));
            // An equation is read as MathCAT speaks it.
            let text = match run.math.as_deref() {
                Some(m) => format!(" {} ", crate::math_speech::speak_or(m, &run.text)),
                None => run.text.clone(),
            };
            match out.last_mut() {
                Some((t, last)) if *last == style => t.push_str(&text),
                _ => out.push((text, style)),
            }
        }
        out
    }

    /// The effects a block renders through: its style's own effects if it
    /// has any, otherwise the whole profile's effects, otherwise none (no
    /// profile selected).
    fn effects_for_block(&self, block: &Block) -> scanmaster_core::audio_effects::VoiceEffectSettings {
        if self.profile_id.is_none() {
            return Default::default();
        }
        match self.styles.get(&block.style) {
            Some(style) if !style.effects.is_no_op() => style.effects,
            _ => self.profile_effects,
        }
    }

    /// Renders one piece of text with the chosen engine, in `voice_override`
    /// and at `rate_override` when given, at `volume` (0-100).
    /// `open_tags`: SAPI speech tags opened earlier and still open. Tags are
    /// obeyed, never spoken: SAPI voices get SAPI XML, other engines the
    /// text without them (a `<silence>` becoming a pause).
    fn render_text(&self, text: &str, voice_override: Option<&str>, rate_override: Option<i32>, volume: i32, open_tags: &[String]) -> Result<(Vec<f32>, u32), String> {
        let rate = rate_override.unwrap_or(self.settings.rate);
        let voice_id = voice_override.or(self.settings.voice_id.as_deref());
        let tagged = !open_tags.is_empty() || scanmaster_core::sapi_xml::has_tags(text);
        // The pronunciation dictionary for this engine and voice (Speech Settings > Pronunciation).
        let text = crate::pronunciation::rules_for(&self.settings.engine, voice_id).apply_mapped(text, tagged).0;
        // A Windows voice that cannot read numbers and addresses (LFM3 Audio) gets them written out.
        let text = if self.settings.engine == "sapi5" { crate::pronunciation::for_sapi_voice(voice_id, text, tagged).0 } else { text };
        let text = text.as_str();
        let parts = if tagged { scanmaster_core::sapi_xml::plain_parts(text) } else { vec![(text.to_string(), 0)] };
        let (mut pcm, sample_rate) = match self.settings.engine.as_str() {
            "winrt" => {
                let speaking_rate = crate::winrt_tts::sapi_rate_to_speaking_rate(rate);
                crate::speech_manager::join_parts(&parts, |t| {
                    let wav = crate::winrt_tts::synthesize_to_wav_blocking(t, voice_id, speaking_rate).map_err(|e| format!("{e:?}"))?;
                    let audio = scanmaster_core::audio_export::read_wav(&wav)?;
                    Ok((audio.samples, audio.sample_rate))
                })?
            }
            "piper" | "kokoro" | "supertonic" | "neuralvoices" | "lfm3audio" => {
                let mut models = self.neural.lock().unwrap();
                let key = if self.settings.engine == "piper" { voice_id.unwrap_or_default().to_string() } else { String::new() };
                if !models.contains_key(&key) {
                    let kind = crate::speech_manager::NeuralEngine::from_str(&self.settings.engine)
                        .ok_or_else(|| format!("unknown engine {}", self.settings.engine))?;
                    models.insert(key.clone(), crate::speech_manager::LoadedNeural::load(kind, &self.home_dir, voice_id)?);
                }
                let model = models.get_mut(&key).unwrap();
                if let Some(voice) = voice_id {
                    model.set_voice(&self.home_dir, voice);
                }
                crate::speech_manager::join_parts(&parts, |t| model.synthesize(t, rate))?
            }
            engine if crate::engine_host::is_host_engine(engine) => {
                let voice = crate::speech_manager::hosted_voice(&self.home_dir, engine, voice_id).ok_or("The speech engine program has no voices. Install it again in the Plugin Manager.")?;
                crate::speech_manager::join_parts(&parts, |t| crate::engine_host::synthesize_timed(&self.home_dir, engine, &voice, t, rate).map(|(pcm, r, _)| (pcm, r)))?
            }
            engine if crate::cloud_tts::is_cloud_engine(engine) => {
                let provider = self.cloud.as_ref().ok_or("The cloud voice provider is not set up any more. Set it up in Preferences, Cloud TTS.")?;
                let voice = crate::cloud_tts::voice_or_first(provider, voice_id);
                crate::speech_manager::join_parts(&parts, |t| crate::cloud_tts::synthesize_cached(provider, &voice, t, rate))?
            }
            // An engine this export has no way to speak with is said, not handed to Windows speech with a voice it
            // does not have (which failed with an error that told nothing).
            other if other != "sapi5" && !other.is_empty() => return Err(format!("Save as Audio cannot use the speech engine \"{other}\". Choose another engine.")),
            _ => {
                // SAPI applies the volume itself (at full volume when the loudness is levelled: the caller then
                // levels the piece and gives it its volume).
                let volume = if self.level { 100 } else { volume };
                let wav = if tagged {
                    let (xml, _, _) = scanmaster_core::sapi_xml::to_sapi_xml(text, open_tags);
                    with_online_retries(|| crate::synthesize_sapi5_to_wav_with_voice(&xml, rate, volume, voice_id, true))?
                } else {
                    with_online_retries(|| crate::synthesize_sapi5_to_wav_with_voice(text, rate, volume, voice_id, false))?
                };
                let audio = scanmaster_core::audio_export::read_wav(&wav)?;
                return Ok((audio.samples, audio.sample_rate));
            }
        };
        if volume < 100 && !self.level {
            let gain = volume.max(0) as f32 / 100.0;
            pcm.iter_mut().for_each(|s| *s *= gain);
        }
        Ok((pcm, sample_rate))
    }

    /// Renders one whole chapter's blocks, sequentially within the
    /// chapter (so per-block voice switches and pauses stay in order), to
    /// one combined `(samples, sample_rate)`. Blank blocks are skipped.
    /// Between blocks goes the style's pause after, else Preferences'
    /// paragraph pause (0.3 s when that is 0), and between the sentences of
    /// a block Preferences' sentence pause, as in live reading.
    fn render_chapter(&self, chapter: &AudioChapter, cancel: &AtomicBool) -> Result<(Vec<f32>, u32, usize), String> {
        let mut samples: Vec<f32> = Vec::new();
        // Where each stretch of `samples` sits between the speakers: (start, end, pan).
        let mut pans: Vec<(usize, usize, f32)> = Vec::new();
        let mut sample_rate = 24000u32;
        let mut got_any = false;
        // One levelling for the chapter: a piece's gain follows the one before it.
        let mut leveler = scanmaster_core::loudness::Leveler::new();
        // SAPI speech tags still open (a tag can span pieces).
        let mut open_tags: Vec<String> = Vec::new();

        for block in &chapter.blocks {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let text = block_text(block);
            let text = text.trim();
            if text.is_empty() { continue; }

            let style = self.block_style(block);
            if style.pause_before_ms > 0 {
                samples.extend(silence(sample_rate, style.pause_before_ms as f64 / 1000.0));
            }
            // Each stretch in a character style (a speaker in a dialogue) in
            // that style's voice, rate, volume, pauses and effects; the rest
            // in the paragraph's.
            let mut pcm = Vec::new();
            let mut pcm_pans: Vec<(usize, usize, f32)> = Vec::new();
            for (segment, char_style) in self.char_segments(block) {
                let seg_text = segment.trim();
                if seg_text.is_empty() {
                    continue;
                }
                let inline = char_style.as_deref().and_then(|n| self.style_named(n));
                let seg_style = inline.clone().unwrap_or_else(|| style.clone());
                if let Some(i) = &inline {
                    if i.pause_before_ms > 0 {
                        pcm.extend(silence(sample_rate, i.pause_before_ms as f64 / 1000.0));
                    }
                }
                let volume = seg_style.volume.unwrap_or(self.settings.volume);
                let pieces = if self.pause_sentence_ms > 0 {
                    crate::speech_manager::sentences(seg_text)
                } else {
                    vec![seg_text.to_string()]
                };
                let mut seg_pcm = Vec::new();
                for (i, piece) in pieces.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("cancelled".to_string());
                    }
                    let tags_before = std::mem::take(&mut open_tags);
                    open_tags = scanmaster_core::sapi_xml::open_tags_after(piece, &tags_before);
                    if scanmaster_core::sapi_xml::strip_tags(piece).trim().is_empty() {
                        // Only tags: just the silence they ask for, if any.
                        let ms: u32 = scanmaster_core::sapi_xml::plain_parts(piece).iter().map(|(_, ms)| *ms).sum();
                        seg_pcm.extend(silence(sample_rate, ms as f64 / 1000.0));
                        continue;
                    }
                    if self.settings.engine == crate::lfm3_audio::ENGINE {
                        crate::lfm3_audio::set_pitch(seg_style.pitch);
                    }
                    crate::engine_host::set_pitch(seg_style.pitch);
                    let (mut piece_pcm, sr) = self.render_text(piece, seg_style.voice_id.as_deref(), seg_style.rate, volume, &tags_before)?;
                    if self.level {
                        // Levelled first, then given its volume (render_text left the piece at full volume).
                        leveler.level(&mut piece_pcm, sr);
                        if volume < 100 {
                            let gain = volume.max(0) as f32 / 100.0;
                            piece_pcm.iter_mut().for_each(|s| *s *= gain);
                        }
                    }
                    sample_rate = sr;
                    seg_pcm.extend(piece_pcm);
                    if i + 1 < pieces.len() {
                        seg_pcm.extend(silence(sample_rate, self.pause_sentence_ms as f64 / 1000.0));
                    }
                }
                let own_pitch = self.settings.engine == crate::lfm3_audio::ENGINE
                    || (crate::engine_host::is_host_engine(&self.settings.engine) && crate::engine_host::handles_pitch(&self.home_dir, &self.settings.engine));
                if seg_style.pitch != 0 && !own_pitch {
                    seg_pcm = scanmaster_core::pitch::shift(&seg_pcm, sample_rate, scanmaster_core::pitch::semitones_for_setting(seg_style.pitch));
                }
                let effects = match char_style.as_deref().and_then(|n| self.styles.get(n)) {
                    Some(e) if !e.effects.is_no_op() => e.effects,
                    _ => self.effects_for_block(block),
                };
                if !effects.is_no_op() {
                    let mut chain = scanmaster_core::audio_effects::build_chain(sample_rate, 1, &effects);
                    scanmaster_core::audio_effects::apply_chain(&mut chain, &mut seg_pcm, 1);
                }
                // The stretch sits where its style puts it, else where the profile does.
                let pan = if seg_style.pan != 0.0 { seg_style.pan } else { self.profile_pan };
                pcm_pans.push((pcm.len(), pcm.len() + seg_pcm.len(), pan));
                pcm.extend(seg_pcm);
                if let Some(i) = &inline {
                    if i.pause_after_ms > 0 {
                        pcm.extend(silence(sample_rate, i.pause_after_ms as f64 / 1000.0));
                    }
                }
            }
            let base = samples.len();
            pans.extend(pcm_pans.into_iter().map(|(s, e, p)| (base + s, base + e, p)));
            samples.extend_from_slice(&pcm);
            got_any = true;
            let after_ms = if style.pause_after_ms > 0 {
                style.pause_after_ms
            } else if self.pause_paragraph_ms > 0 {
                self.pause_paragraph_ms.max(if scanmaster_core::audio_export::ends_sentence(text) { self.pause_sentence_ms } else { 0 })
            } else {
                300
            };
            samples.extend(silence(sample_rate, after_ms as f64 / 1000.0));
        }
        if !got_any {
            return Ok((Vec::new(), sample_rate, if self.stereo { 2 } else { 1 }));
        }
        if self.stereo {
            return Ok((scanmaster_core::audio_export::pan_ranges_to_stereo(&samples, &pans), sample_rate, 2));
        }
        Ok((samples, sample_rate, 1))
    }
}

/// One chapter's rendering result, written straight to a temp WAV file as
/// soon as it's ready - real bug fixed here (memory-bounded rendering):
/// this used to be `Vec<(String, Vec<u8>)>` holding EVERY chapter's WAV
/// bytes in memory for the whole document before any encoding happened at
/// all.
struct RenderedChapter {
    title: String,
    temp_wav: PathBuf,
    duration_secs: f64,
    sample_rate: u32,
}

/// Renders `chapters` in parallel (bounded by `settings.priority`'s
/// degree) to per-chapter temp WAV files under `temp_dir`, reporting
/// progress via `on_progress(completed, total)` as each chapter finishes
/// (not necessarily in chapter order) and honoring `cancel` between
/// chapters. Returns results in real chapter order regardless of
/// completion order.
fn render_chapters_parallel(
    ctx: &RenderContext,
    chapters: &[AudioChapter],
    temp_dir: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u32, u32) + Sync),
) -> Result<Vec<RenderedChapter>, String> {
    let total = chapters.len();
    let next_index = AtomicUsize::new(0);
    let completed = AtomicUsize::new(0);
    // One chapter failing ends the export, so the others stop rather than render (and, for a
    // cloud voice, pay for) what will not be used.
    let failed = AtomicBool::new(false);
    let results: Vec<Mutex<Option<Result<RenderedChapter, String>>>> =
        (0..total).map(|_| Mutex::new(None)).collect();
    let degree = degree_for_priority(ctx.settings.priority).min(total.max(1));

    std::thread::scope(|scope| {
        for _ in 0..degree {
            scope.spawn(|| {
                unsafe {
                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                }
                loop {
                    if cancel.load(Ordering::Relaxed) || failed.load(Ordering::Relaxed) { break; }
                    let i = next_index.fetch_add(1, Ordering::Relaxed);
                    if i >= total { break; }
                    let chapter = &chapters[i];
                    let result = ctx.render_part(chapter, temp_dir.join(format!("chapter_{i:04}.wav")), cancel);
                    if result.is_err() {
                        failed.store(true, Ordering::Relaxed);
                    }
                    *results[i].lock().unwrap() = Some(result);
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(done as u32, total as u32);
                    // A long export leaves a trail in the log.
                    if done % 100 == 0 {
                        scanmaster_core::logging::log_info("AudioExport", &format!("Rendered {done} of {total} parts"));
                    }
                    unsafe { windows::Win32::System::Com::CoUninitialize(); }
                    // Re-initialize for this worker's next iteration - a
                    // plain std::thread::scope worker keeps running the
                    // loop body, so CoUninitialize/CoInitializeEx must
                    // bracket each chapter render, not the whole thread,
                    // to leave the apartment in a clean per-call state the
                    // same way `render_and_ocr_blocking` brackets its own
                    // single call.
                    unsafe {
                        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                    }
                }
                unsafe { windows::Win32::System::Com::CoUninitialize(); }
            });
        }
    });

    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".to_string());
    }
    let mut out = Vec::with_capacity(total);
    let mut unfinished = false;
    for slot in &results {
        match slot.lock().unwrap().take() {
            Some(Ok(r)) => out.push(r),
            // The real error, not a later chapter that never got its turn.
            Some(Err(e)) => return Err(e),
            None => unfinished = true,
        }
    }
    if unfinished {
        return Err("a chapter never finished rendering".to_string());
    }
    Ok(out)
}

/// Real entry point both "Save as Audio" and "Batch Convert Audio" call -
/// plans chapters from `doc` per `settings.split_mode`, renders them
/// (parallel, memory-bounded, per-style-aware), and writes the final
/// output. `progress_report`'s `(done, total)` already accounts for a
/// batch caller's own outer file-count scaling (pass a closure that maps
/// this document's own 0..=total range into the batch's overall range).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_document_to_audio(
    doc: &Document,
    settings: &AudioRenderSettings,
    output: AudioOutputTarget,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u32, u32) + Sync),
) -> Result<(), String> {
    let chapters = match settings.split_mode {
        AudioSplitMode::SingleFile => single_chapter(doc, "Audio"),
        AudioSplitMode::SingleFileWithChapters => plan_chapters(doc, settings.heading_level),
        AudioSplitMode::SeparateFilesByHeading => plan_chapters(doc, settings.heading_level),
        AudioSplitMode::SeparateFilesByPageCount => plan_chapters_by_page_count(doc, settings.pages_per_file.max(1) as usize),
    };
    if chapters.is_empty() {
        return Err("Nothing to export.".to_string());
    }

    let temp_dir = std::env::temp_dir().join(format!("scanmaster_audio_export_{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let cleanup = |temp_dir: &Path| { let _ = std::fs::remove_dir_all(temp_dir); };

    let ctx = RenderContext::new(settings.clone());
    scanmaster_core::logging::log_info(
        "AudioExport",
        &format!(
            "Start: engine {}, voice {}, {:?}, {} chapter(s), {} block(s)",
            settings.engine,
            settings.voice_id.as_deref().unwrap_or("(default)"),
            settings.split_mode,
            chapters.len(),
            chapters.iter().map(|c| c.blocks.len()).sum::<usize>()
        ),
    );
    if matches!(settings.split_mode, AudioSplitMode::SeparateFilesByHeading | AudioSplitMode::SeparateFilesByPageCount) {
        let result = write_files_as_they_finish(&ctx, &chapters, settings, &output, &doc.metadata.author, &temp_dir, cancel, on_progress);
        cleanup(&temp_dir);
        ctx.finish_parts(result.is_ok());
        log_outcome(&result);
        return result;
    }
    // Chapters are rendered as small parts, several at once, and joined
    // again: one chapter (a whole book in single-file mode) used to be
    // rendered paragraph after paragraph on one thread, with the progress
    // bar standing still until the very end - with an online voice (3-6 s a
    // paragraph) that was hours with nothing to show, and looked frozen.
    let (parts, owners) = split_into_parts(&chapters, PART_BLOCKS);
    let result = render_chapters_parallel(&ctx, &parts, &temp_dir, cancel, on_progress)
        .and_then(|rendered| join_parts(rendered, &owners, &chapters, &temp_dir))
        .and_then(|rendered| write_output(&rendered, settings, &output, &doc.metadata.title, &doc.metadata.author));
    cleanup(&temp_dir);
    ctx.finish_parts(result.is_ok());
    log_outcome(&result);
    result
}

fn log_outcome(result: &Result<(), String>) {
    match result {
        Ok(()) => scanmaster_core::logging::log_info("AudioExport", "Finished"),
        Err(e) => scanmaster_core::logging::log_warn("AudioExport", &format!("Stopped: {e}")),
    }
}

/// One file per chapter (by heading or page count): each chapter's file is
/// written as soon as the chapter is rendered (its parts still several at
/// once), so files appear as the export goes and a stop part-way keeps the
/// ones done. (All files used to be written only after the whole book.)
#[allow(clippy::too_many_arguments)]
fn write_files_as_they_finish(
    ctx: &RenderContext,
    chapters: &[AudioChapter],
    settings: &AudioRenderSettings,
    output: &AudioOutputTarget,
    doc_author: &str,
    temp_dir: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u32, u32) + Sync),
) -> Result<(), String> {
    let AudioOutputTarget::Folder(dir) = output else {
        return Err("no output folder chosen".to_string());
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let ffmpeg = crate::ffmpeg::find_ffmpeg();
    let ffmpeg_available = crate::ffmpeg::is_ffmpeg_available(&ffmpeg);
    let (parts, owners) = split_into_parts(chapters, PART_BLOCKS);
    let total = parts.len() as u32;
    let mut done_before = 0u32;
    let mut written = 0;
    for (c, chapter) in chapters.iter().enumerate() {
        let mine: Vec<AudioChapter> = parts.iter().zip(&owners).filter(|(_, &o)| o == c).map(|(p, _)| p.clone()).collect();
        let count = mine.len() as u32;
        let offset = done_before;
        let progress = |done: u32, _: u32| on_progress(offset + done, total);
        let rendered = render_chapters_parallel(ctx, &mine, temp_dir, cancel, &progress)?;
        done_before += count;
        let joined = join_parts(rendered, &vec![0; count as usize], std::slice::from_ref(chapter), temp_dir)?
            .pop()
            .ok_or("a chapter produced nothing")?;
        if joined.duration_secs <= 0.0 {
            let _ = std::fs::remove_file(&joined.temp_wav);
            continue;
        }
        written += 1;
        let stem = format!("{written:02}_{}", sanitize_for_filename(&joined.title));
        let dest = if settings.format == scanmaster_core::audio_export::AudioFormat::Wav || !ffmpeg_available {
            let dest = dir.join(format!("{stem}.wav"));
            std::fs::copy(&joined.temp_wav, &dest).map_err(|e| e.to_string())?;
            dest
        } else {
            let dest = dir.join(format!("{stem}{}", settings.format.extension()));
            let opts = crate::ffmpeg::EncodeOptions {
                title: Some(&joined.title),
                author: (!doc_author.trim().is_empty()).then_some(doc_author),
                track: Some(written as i32),
                ..Default::default()
            };
            crate::ffmpeg::encode(&ffmpeg, &joined.temp_wav, &dest, settings.format, &settings.bitrate, &opts)?;
            dest
        };
        let _ = std::fs::remove_file(&joined.temp_wav);
        scanmaster_core::logging::log_info("AudioExport", &format!("Wrote {} ({:.0} s)", dest.display(), joined.duration_secs));
    }
    if written == 0 {
        return Err("Nothing to export.".to_string());
    }
    Ok(())
}

/// Paragraphs per part (see `render_document_to_audio`).
const PART_BLOCKS: usize = 3;

/// Splits each chapter into parts of at most `per_part` blocks; returns the
/// parts and, for each, the index of its chapter.
fn split_into_parts(chapters: &[AudioChapter], per_part: usize) -> (Vec<AudioChapter>, Vec<usize>) {
    let mut parts = Vec::new();
    let mut owners = Vec::new();
    for (c, chapter) in chapters.iter().enumerate() {
        if chapter.blocks.is_empty() {
            parts.push(AudioChapter { title: chapter.title.clone(), blocks: Vec::new() });
            owners.push(c);
            continue;
        }
        let blocks = scanmaster_core::audio_export::join_wrapped_lines(&chapter.blocks);
        if blocks.is_empty() {
            parts.push(AudioChapter { title: chapter.title.clone(), blocks: Vec::new() });
            owners.push(c);
            continue;
        }
        for chunk in blocks.chunks(per_part.max(1)) {
            parts.push(AudioChapter { title: chapter.title.clone(), blocks: chunk.to_vec() });
            owners.push(c);
        }
    }
    (parts, owners)
}

/// Joins each chapter's rendered parts, in order, into one WAV per chapter.
fn join_parts(parts: Vec<RenderedChapter>, owners: &[usize], chapters: &[AudioChapter], temp_dir: &Path) -> Result<Vec<RenderedChapter>, String> {
    let mut grouped: Vec<Vec<RenderedChapter>> = (0..chapters.len()).map(|_| Vec::new()).collect();
    for (part, &owner) in parts.into_iter().zip(owners) {
        grouped[owner].push(part);
    }
    let mut out = Vec::with_capacity(chapters.len());
    for (c, mut group) in grouped.into_iter().enumerate() {
        let title = chapters[c].title.clone();
        if group.len() == 1 {
            let mut only = group.pop().unwrap();
            only.title = title;
            out.push(only);
            continue;
        }
        let mut samples: Vec<f32> = Vec::new();
        let mut sample_rate = 0u32;
        let mut channels = 1usize;
        for part in &group {
            let bytes = std::fs::read(&part.temp_wav).map_err(|e| e.to_string())?;
            let audio = scanmaster_core::audio_export::read_wav_interleaved(&bytes)?;
            if sample_rate == 0 {
                sample_rate = audio.sample_rate;
                channels = audio.channels.max(1);
            }
            samples.extend_from_slice(&audio.samples);
            let _ = std::fs::remove_file(&part.temp_wav);
        }
        let sample_rate = sample_rate.max(1);
        let temp_wav = temp_dir.join(format!("joined_{c:04}.wav"));
        std::fs::write(&temp_wav, scanmaster_core::audio_export::write_wav_channels(&samples, sample_rate, channels)).map_err(|e| e.to_string())?;
        out.push(RenderedChapter { title, temp_wav, duration_secs: samples.len() as f64 / (sample_rate as f64 * channels as f64), sample_rate });
    }
    Ok(out)
}

fn write_output(
    rendered: &[RenderedChapter],
    settings: &AudioRenderSettings,
    output: &AudioOutputTarget,
    doc_title: &str,
    doc_author: &str,
) -> Result<(), String> {
    use scanmaster_core::audio_export::AudioFormat as Fmt;
    use scanmaster_core::audio_export::AudioSplitMode as SM;

    let real_chapters: Vec<&RenderedChapter> = rendered.iter().filter(|r| r.duration_secs > 0.0).collect();
    if real_chapters.is_empty() {
        return Err("Nothing to export.".to_string());
    }

    let ffmpeg = crate::ffmpeg::find_ffmpeg();
    let ffmpeg_available = crate::ffmpeg::is_ffmpeg_available(&ffmpeg);

    let AudioOutputTarget::SingleFile(path) = output else {
        return Err("no output path chosen".to_string());
    };

    // Real chapter timestamps, computed analytically from each rendered
    // chapter's own known sample count/rate - no re-decoding needed.
    let mut chapter_marks: Vec<(String, f64, f64)> = Vec::new();
    let mut cursor = 0.0;
    for chapter in &real_chapters {
        let start = cursor;
        cursor += chapter.duration_secs;
        chapter_marks.push((chapter.title.clone(), start, cursor));
    }
    let want_chapters = matches!(settings.split_mode, SM::SingleFileWithChapters) && settings.format.supports_chapters();

    if ffmpeg_available {
        // Real bounded-memory path: encode straight from the per-chapter
        // temp WAV files via ffmpeg's own concat demuxer - never loads
        // the whole document's PCM into one Rust-side buffer, unlike the
        // fallback below.
        let concat_list_path = path.with_extension("concat.txt");
        write_concat_list(&concat_list_path, real_chapters.iter().map(|c| c.temp_wav.as_path()))?;

        let chapters_meta_path = path.with_extension("chapters.txt");
        let mut opts = crate::ffmpeg::EncodeOptions {
            title: (!doc_title.trim().is_empty()).then_some(doc_title),
            author: (!doc_author.trim().is_empty()).then_some(doc_author),
            input_is_concat_list: true,
            ..Default::default()
        };
        if want_chapters && !chapter_marks.is_empty() {
            crate::ffmpeg::write_chapter_metadata(&chapters_meta_path, Some(doc_title), Some(doc_author), &chapter_marks)?;
            opts.chapters_metadata_path = Some(&chapters_meta_path);
        }
        let bitrate = if settings.format == Fmt::Wav { "" } else { &settings.bitrate };
        let result = crate::ffmpeg::encode(&ffmpeg, &concat_list_path, path, settings.format, bitrate, &opts);
        let _ = std::fs::remove_file(&concat_list_path);
        if want_chapters {
            let _ = std::fs::remove_file(&chapters_meta_path);
        }
        return result;
    }

    // Fallback (no ffmpeg): full in-memory concatenation, same approach
    // this pipeline always used before this rewrite - a real, but rare,
    // degraded path (WAV output still works with no external dependency;
    // any other format without ffmpeg can't be produced at all).
    let mut all_samples: Vec<f32> = Vec::new();
    let mut sample_rate = 24000u32;
    let mut channels = 1usize;
    for chapter in &real_chapters {
        let bytes = std::fs::read(&chapter.temp_wav).map_err(|e| e.to_string())?;
        let audio = scanmaster_core::audio_export::read_wav_interleaved(&bytes)?;
        sample_rate = audio.sample_rate;
        channels = audio.channels.max(1);
        all_samples.extend_from_slice(&audio.samples);
    }
    let combined_wav = scanmaster_core::audio_export::write_wav_channels(&all_samples, sample_rate, channels);
    if settings.format == Fmt::Wav {
        std::fs::write(path, &combined_wav).map_err(|e| e.to_string())?;
        Ok(())
    } else {
        let wav_path = path.with_extension("wav");
        std::fs::write(&wav_path, &combined_wav).map_err(|e| e.to_string())?;
        Err(format!("ffmpeg not found - saved as WAV instead at {}", wav_path.display()))
    }
}

/// Writes a real ffconcat demuxer list - `ffmpeg -f concat -safe 0 -i
/// <this file>` reads it as a sequence of input files to join, which is
/// exactly `EncodeOptions::input_is_concat_list`'s existing contract.
/// Paths are single-quoted with embedded single-quotes escaped per
/// ffconcat's own documented syntax.
fn write_concat_list<'a>(path: &Path, files: impl Iterator<Item = &'a Path>) -> Result<(), String> {
    let mut out = String::from("ffconcat version 1.0\n");
    for f in files {
        let escaped = f.to_string_lossy().replace('\'', "'\\''");
        out.push_str(&format!("file '{escaped}'\n"));
    }
    std::fs::write(path, out).map_err(|e| format!("failed to write concat list: {e}"))
}

/// Checks an export that says it worked really left something behind: a file with something in it, or a folder with
/// files.
pub(crate) fn check_was_made(target: &Path) -> Result<(), String> {
    let made = if target.is_dir() {
        std::fs::read_dir(target).is_ok_and(|mut entries| entries.next().is_some())
    } else {
        std::fs::metadata(target).is_ok_and(|m| m.len() > 44)
    };
    if made {
        Ok(())
    } else {
        Err(format!("the export finished but nothing was written at {}. Another program, such as an antivirus program, may have removed it.", target.display()))
    }
}

/// Strips characters that are invalid in Windows filenames from a chapter
/// title, for the "separate files" split modes' per-chapter filenames.
pub(crate) fn sanitize_for_filename(title: &str) -> String {
    let cleaned: String = title.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { "chapter".to_string() } else { trimmed.chars().take(60).collect() }
}

#[cfg(test)]
mod part_tests {
    use super::*;

    #[test]
    fn uuids_are_version_4() {
        for _ in 0..50 {
            let u = uuid_v4();
            assert_eq!(u.len(), 36, "{u}");
            assert_eq!(&u[14..15], "4", "{u}");
            assert!(matches!(&u[19..20], "8" | "9" | "a" | "b"), "{u}");
        }
    }

    #[test]
    fn a_used_folder_gets_a_new_name_and_zips_hold_the_folder() {
        let base = std::env::temp_dir().join(format!("sm_fresh_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let book = base.join("Book");
        assert_eq!(fresh_folder(book.clone()), book, "not there yet");
        std::fs::create_dir_all(&book).unwrap();
        assert_eq!(fresh_folder(book.clone()), book, "empty");
        std::fs::write(book.join("a.mp3"), b"x").unwrap();
        std::fs::write(book.join("ncc.html"), b"<html/>").unwrap();
        assert_eq!(fresh_folder(book.clone()), base.join("Book (2)"));
        let zip_path = zip_folder(&book).unwrap();
        assert_eq!(zip_path, base.join("Book.zip"));
        let names: Vec<String> = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap().file_names().map(|n| n.unwrap().into_owned()).collect();
        assert_eq!(names.len(), 2);
        assert!(names.iter().all(|n| n.starts_with("Book/")), "{names:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn chapters_split_into_parts_that_remember_their_chapter() {
        let block = |t: &str| Block { runs: vec![scanmaster_core::Run { text: t.into(), ..Default::default() }], ..Default::default() };
        let chapters = vec![
            AudioChapter { title: "One".into(), blocks: (0..13).map(|i| block(&i.to_string())).collect() },
            AudioChapter { title: "Two".into(), blocks: vec![block("x")] },
            AudioChapter { title: "Empty".into(), blocks: Vec::new() },
        ];
        let (parts, owners) = split_into_parts(&chapters, 6);
        assert_eq!(parts.iter().map(|p| p.blocks.len()).collect::<Vec<_>>(), vec![6, 6, 1, 1, 0]);
        assert_eq!(owners, vec![0, 0, 0, 1, 2]);
        assert_eq!(parts[2].blocks[0].runs[0].text, "12", "order kept");
    }
}


// ---------------------------------------------------------------------------
// Talking books (DAISY 2.02, DAISY 3, EPUB 3 with media overlays)
// ---------------------------------------------------------------------------

/// The paragraphs a talking book reads, in order: the document's blocks
/// with wrapped lines joined, a table read row by row, and blank ones left
/// out. Each is (its kind, its text as shown, the block to speak).
fn book_items(doc: &Document) -> Vec<(scanmaster_core::talking_book::ItemKind, String, Block)> {
    use scanmaster_core::talking_book::ItemKind;
    use scanmaster_core::BlockType;
    let mut flat: Vec<Block> = Vec::new();
    for b in doc.pages.iter().flat_map(|p| p.blocks.iter()) {
        match &b.table_rows {
            Some(rows) if b.block_kind == BlockType::Table => {
                for row in rows {
                    let text = row
                        .iter()
                        .map(|cell| cell.iter().map(block_text).collect::<Vec<_>>().join(" ").trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    if !text.is_empty() {
                        flat.push(Block { runs: vec![scanmaster_core::Run { text, ..Default::default() }], ..Default::default() });
                    }
                }
            }
            _ => flat.push(b.clone()),
        }
    }
    scanmaster_core::audio_export::join_wrapped_lines(&flat)
        .into_iter()
        .filter_map(|b| {
            let text = block_text(&b).split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                return None;
            }
            let (kind, shown) = match b.block_kind {
                BlockType::Heading => (ItemKind::Heading(b.level.clamp(1, 6) as u8), text),
                BlockType::List => (ItemKind::ListItem, text),
                BlockType::Quote => (ItemKind::Quote, text),
                BlockType::Image => (ItemKind::Image, format!("Image: {text}")),
                _ => (ItemKind::Paragraph, text),
            };
            Some((kind, shown, b))
        })
        .collect()
}

/// Makes a talking book of `doc` read with `settings` (the chosen speech
/// profile, voice, rate...): a DAISY book's files go in the folder `output`,
/// an EPUB is the file `output`. Each paragraph is rendered on its own, so
/// the book knows where it is in its section's audio and players can
/// highlight it as it is read. The book is then checked (ScanMaster's own
/// check of every kind; EPUBCheck too for an EPUB, when it is installed):
/// returns what the check found, as a few lines to show.
pub(crate) fn render_talking_book(
    doc: &Document,
    settings: &AudioRenderSettings,
    kind: scanmaster_core::talking_book::BookKind,
    output: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u32, u32) + Sync),
) -> Result<String, String> {
    use scanmaster_core::talking_book::{audio_file_name, book_files, BookInfo, BookKind, Item, ItemKind, Section};
    let items = book_items(doc);
    if items.is_empty() {
        return Err("Nothing to export.".to_string());
    }
    let temp_dir = std::env::temp_dir().join(format!("scanmaster_talking_book_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).map_err(|e| e.to_string())?;
    let ctx = RenderContext::new(settings.clone());
    let result = (|| -> Result<String, String> {
        scanmaster_core::logging::log_info(
            "AudioExport",
            &format!("Talking book ({}): engine {}, {} paragraph(s)", kind.name(), settings.engine, items.len()),
        );
        // Every paragraph rendered on its own (several at once).
        let parts: Vec<AudioChapter> = items.iter().map(|(_, _, b)| AudioChapter { title: String::new(), blocks: vec![b.clone()] }).collect();
        let rendered = render_chapters_parallel(&ctx, &parts, &temp_dir, cancel, on_progress)?;
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_string());
        }

        // Sections from heading to heading, each paragraph's clip in its
        // section's audio.
        let ffmpeg = crate::ffmpeg::find_ffmpeg();
        let ffmpeg_available = crate::ffmpeg::is_ffmpeg_available(&ffmpeg);
        let (ext, format) = if !ffmpeg_available {
            ("wav", AudioFormat::Wav)
        } else if matches!(settings.format, AudioFormat::M4a | AudioFormat::M4b) && kind != BookKind::Daisy202 {
            ("m4a", AudioFormat::M4a)
        } else {
            ("mp3", AudioFormat::Mp3)
        };
        let mut sections: Vec<Section> = Vec::new();
        let mut section_wavs: Vec<Vec<PathBuf>> = Vec::new();
        for ((kind_of, shown, _), part) in items.iter().zip(&rendered) {
            if part.duration_secs <= 0.0 {
                continue;
            }
            if matches!(kind_of, ItemKind::Heading(_)) || sections.is_empty() {
                let (title, level) = match kind_of {
                    ItemKind::Heading(l) => (shown.clone(), *l),
                    _ => (if doc.metadata.title.trim().is_empty() { "Start".to_string() } else { doc.metadata.title.trim().to_string() }, 1),
                };
                let index = sections.len();
                sections.push(Section { title, level, audio: audio_file_name(kind, index, ext), duration: 0.0, items: Vec::new() });
                section_wavs.push(Vec::new());
            }
            let section = sections.last_mut().unwrap();
            let begin = section.duration;
            section.duration += part.duration_secs;
            section.items.push(Item { kind: *kind_of, text: shown.clone(), begin, end: section.duration });
            section_wavs.last_mut().unwrap().push(part.temp_wav.clone());
        }
        if sections.is_empty() {
            return Err("Nothing to export.".to_string());
        }

        // Each section's audio, encoded into the temp folder.
        let audio_dir = temp_dir.join("book_audio");
        std::fs::create_dir_all(&audio_dir).map_err(|e| e.to_string())?;
        let mut audio_files: Vec<(String, PathBuf)> = Vec::new();
        for (section, wavs) in sections.iter().zip(&section_wavs) {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
            let file_name = section.audio.rsplit('/').next().unwrap_or(&section.audio).to_string();
            let dest = audio_dir.join(&file_name);
            if ffmpeg_available {
                let list = temp_dir.join(format!("{file_name}.concat.txt"));
                write_concat_list(&list, wavs.iter().map(|p| p.as_path()))?;
                let opts = crate::ffmpeg::EncodeOptions {
                    title: Some(&section.title),
                    author: (!doc.metadata.author.trim().is_empty()).then_some(doc.metadata.author.as_str()),
                    input_is_concat_list: true,
                    ..Default::default()
                };
                crate::ffmpeg::encode(&ffmpeg, &list, &dest, format, &settings.bitrate, &opts)?;
            } else {
                let mut samples = Vec::new();
                let mut rate = 22050;
                let mut channels = 1usize;
                for wav in wavs {
                    let audio = scanmaster_core::audio_export::read_wav_interleaved(&std::fs::read(wav).map_err(|e| e.to_string())?)?;
                    rate = audio.sample_rate;
                    channels = audio.channels.max(1);
                    samples.extend_from_slice(&audio.samples);
                }
                std::fs::write(&dest, scanmaster_core::audio_export::write_wav_channels(&samples, rate, channels)).map_err(|e| e.to_string())?;
            }
            audio_files.push((section.audio.clone(), dest));
        }

        let now = chrono::Utc::now();
        let narrator = settings
            .voice_id
            .as_deref()
            .and_then(|id| crate::speech_manager::voices_for_engine(&settings.engine).into_iter().find(|(_, v)| v == id).map(|(name, _)| name))
            .unwrap_or_else(|| settings.engine.clone());
        let info = BookInfo {
            title: if doc.metadata.title.trim().is_empty() { "Untitled".to_string() } else { doc.metadata.title.trim().to_string() },
            author: doc.metadata.author.trim().to_string(),
            lang: if doc.metadata.lang.trim().is_empty() { "en".to_string() } else { doc.metadata.lang.trim().to_string() },
            identifier: format!("urn:uuid:{}", uuid_v4()),
            date: now.format("%Y-%m-%d").to_string(),
            modified: now.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            narrator,
            generator: format!("ScanMaster {}", env!("CARGO_PKG_VERSION")),
        };
        let texts = book_files(kind, &info, &sections);

        if kind == BookKind::Epub3 {
            write_epub_zip(output, &texts, &audio_files)?;
        } else {
            std::fs::create_dir_all(output).map_err(|e| e.to_string())?;
            for (name, bytes) in &texts {
                std::fs::write(output.join(name), bytes).map_err(|e| format!("{name}: {e}"))?;
            }
            for (name, path) in &audio_files {
                std::fs::copy(path, output.join(name)).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        scanmaster_core::logging::log_info(
            "AudioExport",
            &format!("Wrote {} ({} section(s), {:.0} s)", output.display(), sections.len(), sections.iter().map(|s| s.duration).sum::<f64>()),
        );

        // Checked: links, ids, clips, headings - and EPUBCheck for an EPUB.
        let durations: Vec<(String, f64)> = sections.iter().map(|s| (s.audio.clone(), s.duration)).collect();
        let mut problems = scanmaster_core::talking_book::check(kind, &texts, &durations);
        let mut checked_by = vec!["ScanMaster's book check".to_string()];
        if kind == BookKind::Epub3 {
            match run_epubcheck(output) {
                Some(Ok((version, found))) => {
                    checked_by.push(format!("EPUBCheck {version}"));
                    problems.extend(found);
                }
                Some(Err(e)) => problems.push(format!("EPUBCheck could not check the book: {e}")),
                None => {}
            }
        }
        for p in &problems {
            scanmaster_core::logging::log_warn("AudioExport", &format!("Book check: {p}"));
        }
        let by = checked_by.join(" and ");
        Ok(if problems.is_empty() {
            format!("Checked with {by}: no problems found.")
        } else {
            let shown: Vec<String> = problems.iter().take(12).map(|p| format!("- {p}")).collect();
            let more = if problems.len() > 12 { format!("\n(and {} more, in the log)", problems.len() - 12) } else { String::new() };
            format!("Checked with {by}: {} problem(s) found.\n{}{more}", problems.len(), shown.join("\n"))
        })
    })();
    let _ = std::fs::remove_dir_all(&temp_dir);
    ctx.finish_parts(result.is_ok());
    log_outcome(&result.as_ref().map(|_| ()).map_err(Clone::clone));
    result
}

/// Runs EPUBCheck (`tools\epubcheck`, on the Java in `tools\jre`) on the
/// EPUB at `path`: `None` when it isn't installed, else its version and the
/// problems it reports (fatal errors, errors and warnings).
fn run_epubcheck(path: &Path) -> Option<Result<(String, Vec<String>), String>> {
    use crate::ffmpeg::NoWindow;
    let home = crate::app_paths_for_dialogs().ok()?.home_directory;
    let java = home.join("tools").join("jre").join("bin").join("java.exe");
    let jar = home.join("tools").join("epubcheck").join("epubcheck.jar");
    if !java.is_file() || !jar.is_file() {
        return None;
    }
    let report = std::env::temp_dir().join(format!("scanmaster_epubcheck_{}.json", std::process::id()));
    let mut cmd = std::process::Command::new(&java);
    cmd.no_window();
    let run = cmd.arg("-jar").arg(&jar).arg(path).arg("--json").arg(&report).output();
    let json = std::fs::read_to_string(&report);
    let _ = std::fs::remove_file(&report);
    Some((|| {
        let out = run.map_err(|e| e.to_string())?;
        let json = json.map_err(|_| String::from_utf8_lossy(&out.stderr).trim().to_string())?;
        let value: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let version = value["checker"]["checkerVersion"].as_str().unwrap_or("").to_string();
        let problems = value["messages"]
            .as_array()
            .map(|messages| {
                messages
                    .iter()
                    .filter(|m| matches!(m["severity"].as_str(), Some("FATAL" | "ERROR" | "WARNING")))
                    .map(|m| {
                        let place = m["locations"][0]["path"].as_str().unwrap_or("");
                        format!("EPUBCheck {} {}: {} ({place})", m["severity"].as_str().unwrap_or("").to_lowercase(), m["ID"].as_str().unwrap_or(""), m["message"].as_str().unwrap_or(""))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok((version, problems))
    })())
}

/// A random (version 4) UUID, as text: 8-4-4-4-12 hexadecimal digits.
/// (EPUBCheck warned that the plain 32 digits used before were no UUID.)
fn uuid_v4() -> String {
    let n = (rand::random::<u128>() & !(0xF000u128 << 64) | (0x4000u128 << 64)) & !(0xC000u128 << 48) | (0x8000u128 << 48);
    let h = format!("{n:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// An EPUB file: `mimetype` first and uncompressed (the format requires
/// it), the text compressed, the audio stored as it is.
fn write_epub_zip(path: &Path, texts: &[(String, Vec<u8>)], audio: &[(String, PathBuf)]) -> Result<(), String> {
    use std::io::Write;
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in texts {
        zip.start_file(name.as_str(), if name == "mimetype" { stored } else { deflated }).map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())?;
    }
    for (name, source) in audio {
        zip.start_file(name.as_str(), stored).map_err(|e| e.to_string())?;
        let mut f = std::fs::File::open(source).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

/// `dir` if it doesn't exist yet or is empty, else "dir (2)", "dir (3)"...:
/// an export never mixes its files with an earlier one's (a DAISY 3 book
/// written where a DAISY 2.02 one was replaced half its files).
pub(crate) fn fresh_folder(dir: PathBuf) -> PathBuf {
    let used = |d: &Path| std::fs::read_dir(d).is_ok_and(|mut entries| entries.next().is_some());
    if !used(&dir) {
        return dir;
    }
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    (2..)
        .map(|n| dir.with_file_name(format!("{name} ({n})")))
        .find(|d| !used(d) && !d.with_file_name(format!("{}.zip", d.file_name().unwrap_or_default().to_string_lossy())).exists())
        .unwrap()
}

/// Zips the folder `dir` (its files, under a folder of the same name) as
/// `dir` + ".zip" next to it; returns the zip's path. Audio is stored as it
/// is (already compressed), the rest compressed.
pub(crate) fn zip_folder(dir: &Path) -> Result<PathBuf, String> {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or("the folder has no name")?;
    let zip_path = dir.with_file_name(format!("{name}.zip"));
    let file = std::fs::File::create(&zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let mut stack = vec![dir.to_path_buf()];
    let mut paths = Vec::new();
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p)
            } else {
                paths.push(p)
            }
        }
    }
    paths.sort();
    for p in paths {
        let rel = p.strip_prefix(dir).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        let already_compressed = matches!(
            p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
            Some("mp3" | "m4a" | "m4b" | "ogg" | "flac")
        );
        let method = if already_compressed { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
        zip.start_file(format!("{name}/{rel}"), zip::write::SimpleFileOptions::default().compression_method(method)).map_err(|e| e.to_string())?;
        let mut f = std::fs::File::open(&p).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut zip).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(zip_path)
}

/// Whether a speech failure is the online service having a passing fault (an "online" voice behind a SAPI
/// adapter talks to a web service): a bad HTTP answer, a timer that expired, a lost connection.
pub(crate) fn is_online_fault(error: &str) -> bool {
    let e = error.to_lowercase();
    ["invalid http status", "timer expired", "timed out", "timeout", "http", "connection", "network", "service unavailable", "0x80004005"].iter().any(|m| e.contains(m))
}

/// Runs a render again, after 3, 8 and 20 seconds, while it fails with a passing fault of an online voice.
/// (Parts are rendered several at a time, which an online service sometimes answers with an error.)
pub(crate) fn with_online_retries<T>(mut render: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut result = render();
    for (n, pause) in [3u64, 8, 20].into_iter().enumerate() {
        match &result {
            Err(e) if is_online_fault(e) => {
                scanmaster_core::logging::log_warn("AudioExport", &format!("the voice failed ({e}); trying again in {pause} s (try {} of 3)", n + 1));
                std::thread::sleep(std::time::Duration::from_secs(pause));
                result = render();
            }
            _ => break,
        }
    }
    result
}

#[cfg(test)]
mod online_retry_tests {
    use super::*;

    #[test]
    fn online_service_faults_are_recognised_and_retried() {
        assert!(is_online_fault("Speak failed: Invalid HTTP status. (0x80004005)"));
        assert!(is_online_fault("Speak failed: Timer Expired"));
        assert!(!is_online_fault("SetBaseStream failed: The parameter is incorrect. (0x80070057)"));
        let tries = std::cell::Cell::new(0);
        let r: Result<u8, String> = with_online_retries(|| {
            tries.set(tries.get() + 1);
            if tries.get() < 2 { Err("Invalid HTTP status".into()) } else { Ok(7) }
        });
        assert_eq!(r, Ok(7));
        assert_eq!(tries.get(), 2);
    }
}

#[cfg(test)]
mod pan_tests {
    use super::*;

    fn style(name: &str, pan: f32) -> crate::preferences_db::ElementSpeechStyle {
        crate::preferences_db::ElementSpeechStyle {
            id: 0,
            profile_id: 1,
            element: name.into(),
            voice_id: String::new(),
            rate: 0,
            volume: 100,
            pitch: 0,
            pan,
            effects: Default::default(),
            pause_before_ms: 0,
            pause_after_ms: 0,
        }
    }

    fn block(text: &str, char_style: &str) -> Block {
        Block { runs: vec![scanmaster_core::Run { text: text.into(), char_style: Some(char_style.into()), ..Default::default() }], ..Default::default() }
    }

    fn context(pans: &[(&str, f32)]) -> RenderContext {
        use scanmaster_core::audio_export::{AudioExportPriority, AudioFormat, AudioSplitMode};
        let settings = AudioRenderSettings {
            format: AudioFormat::Wav,
            split_mode: AudioSplitMode::SingleFile,
            heading_level: 1,
            pages_per_file: 10,
            engine: "sapi5".into(),
            voice_id: None,
            rate: 0,
            volume: 100,
            bitrate: String::new(),
            priority: AudioExportPriority::Normal,
            use_per_style: true,
            profile_id: Some(1),
        };
        let mut ctx = RenderContext::new(settings);
        ctx.styles = pans.iter().map(|(n, p)| (n.to_string(), style(n, *p))).collect();
        ctx.profile_id = Some(1);
        ctx.stereo = pans.iter().any(|(_, p)| *p != 0.0);
        ctx
    }

    /// Energy in the left and right channel of interleaved stereo samples in `range` (of frames).
    fn energy(samples: &[f32], frames: std::ops::Range<usize>) -> (f32, f32) {
        let (mut l, mut r) = (0.0, 0.0);
        for f in frames {
            l += samples[f * 2].abs();
            r += samples[f * 2 + 1].abs();
        }
        (l, r)
    }

    /// Save as Audio and a DAISY book with every engine that is set up beside the test program (a `speech` folder
    /// next to it, with the engine programs and models). Prints what each does.
    ///   cargo test -p scanmaster-app live_export_every_engine -- --ignored --nocapture
    #[test]
    #[ignore = "needs the speech engines installed beside the test program"]
    fn live_export_every_engine() {
        use scanmaster_core::audio_export::{AudioExportPriority, AudioFormat, AudioSplitMode};
        let home = crate::app_paths_for_dialogs().unwrap().home_directory.to_string_lossy().into_owned();
        let mut doc = Document::default();
        doc.metadata.title = "Export test".into();
        doc.pages.push(Default::default());
        for text in ["This is the first paragraph of the export test. It has two sentences.", "And this is the second paragraph."] {
            doc.pages[0].blocks.push(Block { runs: vec![scanmaster_core::Run { text: text.into(), ..Default::default() }], ..Default::default() });
        }
        if let Ok(one) = std::env::var("SM_STRESS_BLOCK") {
            // One awkward paragraph at a time, to see which one an engine cannot speak.
            let long = "The committee reviewed the proposal in detail and asked several questions about the budget. ".repeat(24);
            let samples: [&str; 9] = [
                "***",
                "* * *",
                "—",
                "2024",
                "Visit https://www.example.com/path?q=1 or write to john.doe@example.co.za today.",
                "The total was R1,234,567.89 on 12/03/2024 at 14:35.",
                "...",
                "😀",
                &long,
            ];
            let i: usize = one.parse().unwrap();
            doc.pages[0].blocks.push(Block { runs: vec![scanmaster_core::Run { text: samples[i].to_string(), ..Default::default() }], ..Default::default() });
            println!("stress paragraph {i}: {:?}", &samples[i][..samples[i].len().min(60)]);
        }
        // A longer document: SM_PARAGRAPHS more ordinary paragraphs, each of three sentences and some numbers.
        for n in 0..std::env::var("SM_PARAGRAPHS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) {
            let text = format!("Paragraph number {n} describes the next part of the report, which the committee read carefully before the meeting. It was agreed on 12 March 2024 that the work would continue for another year. Members asked for a shorter summary and a list of the costs.");
            doc.pages[0].blocks.push(Block { runs: vec![scanmaster_core::Run { text, ..Default::default() }], ..Default::default() });
        }
        let mut engines: Vec<String> = crate::speech_manager::available_engines().into_iter().map(|(id, _)| id).collect();
        if let Ok(only) = std::env::var("SM_ENGINES") {
            engines = only.split(',').map(str::to_string).collect();
        }
        println!("engines: {engines:?}");
        let out = std::env::temp_dir().join(format!("sm_export_{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let mut failed = Vec::new();
        for engine in engines {
            let voice_id = std::env::var("SM_VOICE").ok().or_else(|| crate::speech_manager::voices_for_engine(&engine).first().map(|(_, id)| id.clone()));
            let settings = AudioRenderSettings {
                format: AudioFormat::Wav,
                split_mode: AudioSplitMode::SingleFile,
                heading_level: 1,
                pages_per_file: 10,
                engine: engine.clone(),
                voice_id: voice_id.clone(),
                rate: 0,
                volume: 100,
                bitrate: "64k".into(),
                priority: AudioExportPriority::Normal,
                use_per_style: false,
                profile_id: None,
            };
            let cancel = AtomicBool::new(false);
            let safe = engine.replace(':', "_");
            let file = out.join(format!("{safe}.wav"));
            let audio = render_document_to_audio(&doc, &settings, AudioOutputTarget::SingleFile(file.clone()), &cancel, &|_, _| {});
            let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
            let book_dir = out.join(format!("{safe}_daisy"));
            let book = render_talking_book(&doc, &settings, scanmaster_core::talking_book::BookKind::Daisy202, &book_dir, &cancel, &|_, _| {});
            println!("EXPORT {engine} (voice {voice_id:?}): audio {:?} ({size} bytes); daisy {}", audio, match &book { Ok(_) => format!("ok, {} files", std::fs::read_dir(&book_dir).map(|d| d.count()).unwrap_or(0)), Err(e) => format!("ERROR {e}") });
            if audio.is_err() || size < 10_000 || book.is_err() {
                failed.push(engine);
            }
        }
        let _ = std::fs::remove_dir_all(&out);
        assert!(failed.is_empty(), "failed: {failed:?}");
    }

    /// With a real Windows voice: an export stopped by Cancel, or by the output drive going at the last step,
    /// carries on from the pieces kept and makes the same audio as one never stopped. With `SM_CRASH_RUN` set it
    /// only exports into that folder (kill it part-way, then run it again to see it carry on).
    ///   cargo test -p scanmaster-app --bins a_stopped_export -- --ignored --nocapture --test-threads=1
    #[test]
    #[ignore = "speaks with the Windows voice"]
    fn a_stopped_export_carries_on_where_it_stopped() {
        use scanmaster_core::audio_export::{AudioExportPriority, AudioFormat, AudioSplitMode};
        let mut doc = Document::default();
        doc.metadata.title = "Resume test".into();
        doc.pages.push(Default::default());
        for n in 0..36 {
            let text = format!("This is paragraph {n} of the test of carrying on.");
            doc.pages[0].blocks.push(Block { runs: vec![scanmaster_core::Run { text, ..Default::default() }], ..Default::default() });
        }
        let settings = AudioRenderSettings {
            format: AudioFormat::Wav,
            split_mode: AudioSplitMode::SingleFile,
            heading_level: 1,
            pages_per_file: 10,
            engine: "sapi5".into(),
            voice_id: std::env::var("SM_VOICE").ok(),
            rate: 3,
            volume: 100,
            bitrate: "64k".into(),
            priority: AudioExportPriority::VeryLow,
            use_per_style: false,
            profile_id: None,
        };
        let export = |to: &Path, cancel: &AtomicBool, after: u32| {
            let on_progress = |done: u32, _: u32| {
                println!("part {done}");
                if done >= after {
                    cancel.store(true, Ordering::Relaxed);
                }
            };
            render_document_to_audio(&doc, &settings, AudioOutputTarget::SingleFile(to.to_path_buf()), cancel, &on_progress)
        };
        let kept = || std::fs::read_dir(parts_folder()).map(|d| d.count()).unwrap_or(0);
        if let Ok(folder) = std::env::var("SM_CRASH_RUN") {
            let before = kept();
            let result = export(&Path::new(&folder).join("crash.wav"), &AtomicBool::new(false), u32::MAX);
            println!("CRASH RUN: {before} piece(s) kept before, {} reused, {result:?}, {} kept after", PARTS_REUSED.load(Ordering::Relaxed), kept());
            return;
        }
        let out = std::env::temp_dir().join(format!("sm_resume_{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let _ = std::fs::remove_dir_all(parts_folder());

        // Never stopped: the audio to match.
        export(&out.join("whole.wav"), &AtomicBool::new(false), u32::MAX).unwrap();
        let whole = std::fs::read(out.join("whole.wav")).unwrap();
        assert_eq!(kept(), 0, "nothing kept after an export that worked");

        // Cancelled after five parts of twelve.
        assert_eq!(export(&out.join("a.wav"), &AtomicBool::new(false), 5), Err("cancelled".to_string()));
        let after_cancel = kept();
        assert!((5..12).contains(&after_cancel), "{after_cancel}");
        assert_eq!(PARTS_KEPT.load(Ordering::Relaxed), after_cancel);
        assert!(!kept_parts_note().is_empty());

        // All rendered, but the output cannot be written.
        let gone = out.join("no such folder").join("b.wav");
        assert!(export(&gone, &AtomicBool::new(false), u32::MAX).is_err());
        assert_eq!(kept(), 12, "every piece kept");

        // Carried on: the same audio, and the pieces are gone.
        export(&out.join("c.wav"), &AtomicBool::new(false), u32::MAX).unwrap();
        assert_eq!(PARTS_REUSED.load(Ordering::Relaxed), 12);
        assert!(std::fs::read(out.join("c.wav")).unwrap() == whole, "the same audio as an export never stopped");
        assert_eq!(kept(), 0);
        let _ = std::fs::remove_dir_all(&out);
    }

    /// With the real Windows voice: two speakers, one all left, one all right, come out in different channels.
    #[test]
    #[ignore = "speaks with the Windows voice"]
    fn speakers_with_different_pans_come_out_in_different_channels() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let ctx = context(&[("Speaker 1", -1.0), ("Speaker 2", 1.0)]);
        let chapter = AudioChapter { title: "T".into(), blocks: vec![block("The first speaker is on the left.", "Speaker 1"), block("The second speaker is on the right.", "Speaker 2")] };
        let (samples, rate, channels) = ctx.render_chapter(&chapter, &AtomicBool::new(false)).unwrap();
        assert_eq!(channels, 2);
        let frames = samples.len() / 2;
        assert!(frames as u32 > rate, "some speech: {frames} frames");
        let (l1, r1) = energy(&samples, 0..frames / 3);
        let (l2, r2) = energy(&samples, 2 * frames / 3..frames);
        assert!(l1 > 10.0 * r1.max(0.001), "the first speaker is on the left: left {l1}, right {r1}");
        assert!(r2 > 10.0 * l2.max(0.001), "the second speaker is on the right: left {l2}, right {r2}");
    }

    /// With the real Windows voice: the loudness is levelled to the target when asked, and the volume still counts.
    #[test]
    #[ignore = "speaks with the Windows voice"]
    fn an_export_with_levelling_is_at_the_target_loudness_and_keeps_the_volume() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let chapter = AudioChapter { title: "T".into(), blocks: vec![block("Levelling brings every sentence to the same loudness, whatever the voice.", "Speaker 1")] };
        let loudness = |level: bool, volume: i32| {
            let mut ctx = context(&[]);
            ctx.level = level;
            ctx.settings.volume = volume;
            ctx.styles.clear();
            let (samples, rate, _) = ctx.render_chapter(&chapter, &AtomicBool::new(false)).unwrap();
            scanmaster_core::loudness::measure(&samples, rate).unwrap().speech_db
        };
        let plain = loudness(false, 100);
        let levelled = loudness(true, 100);
        let half = loudness(true, 50);
        println!("plain {plain:.1} dB, levelled {levelled:.1} dB, levelled at volume 50 {half:.1} dB");
        assert!((levelled - scanmaster_core::loudness::TARGET_DB).abs() < 1.0, "{levelled}");
        assert!((levelled - half - 6.0).abs() < 1.0, "volume 50 is 6 dB under: {levelled} {half}");
    }

    #[test]
    #[ignore = "speaks with the Windows voice"]
    fn without_any_pan_the_export_stays_mono() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let ctx = context(&[("Speaker 1", 0.0)]);
        let chapter = AudioChapter { title: "T".into(), blocks: vec![block("Just one voice.", "Speaker 1")] };
        let (samples, _, channels) = ctx.render_chapter(&chapter, &AtomicBool::new(false)).unwrap();
        assert_eq!(channels, 1);
        assert!(!samples.is_empty());
    }
}

#[cfg(test)]
mod cloud_export_tests {
    use super::*;
    use crate::cloud_tts::test_support::{serve, wav};
    use scanmaster_core::cloud_tts::{CloudProvider, Kind};

    /// Audio export with a cloud voice: each paragraph is asked of the
    /// service in the chosen voice, and the answers are joined into the file.
    #[test]
    fn an_export_with_a_cloud_voice_asks_the_service_for_each_paragraph_and_writes_the_audio() {
        let (address, seen) = serve(vec![(200, wav()), (200, wav()), (200, wav())]);
        *crate::cloud_tts::TEST_PROVIDERS.lock().unwrap() = Some(vec![CloudProvider {
            id: "t1".into(),
            kind: Kind::OpenAiCompatible,
            name: "Mock".into(),
            endpoint: format!("{address}/v1"),
            model: String::new(),
            api_key: String::new(),
            voices: scanmaster_core::cloud_tts::voices_from_text("af_mock, am_mock"),
        }]);
        // The pronunciation dictionary: one entry for this voice, one for a voice that is not in use.
        use scanmaster_core::pronunciation::{engine_scope, voice_scope, Entry};
        *crate::pronunciation::TEST_ENTRIES.lock().unwrap() = Some(vec![
            Entry { scope: voice_scope("cloud:t1", "am_mock"), word: "Second".into(), replacement: "Zweite".into() },
            Entry { scope: voice_scope("cloud:t1", "af_mock"), word: "Third".into(), replacement: "WrongVoice".into() },
            Entry { scope: engine_scope("cloud:t1"), word: "First".into(), replacement: "Erste".into() },
        ]);
        crate::pronunciation::invalidate();
        let block = |t: &str| Block { runs: vec![scanmaster_core::Run { text: t.into(), ..Default::default() }], ..Default::default() };
        let doc = Document {
            pages: vec![scanmaster_core::dom::Page { blocks: vec![block("First paragraph."), block("Second paragraph."), block("Third paragraph.")], ..Default::default() }],
            ..Default::default()
        };
        let settings = AudioRenderSettings {
            format: AudioFormat::Wav,
            split_mode: AudioSplitMode::SingleFile,
            heading_level: 1,
            pages_per_file: 1,
            engine: "cloud:t1".into(),
            voice_id: Some("am_mock".into()),
            rate: 0,
            volume: 100,
            bitrate: "128k".into(),
            priority: AudioExportPriority::VeryLow,
            use_per_style: false,
            profile_id: None,
        };
        let out = std::env::temp_dir().join(format!("sm_cloud_export_{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&out);
        let result = render_document_to_audio(&doc, &settings, AudioOutputTarget::SingleFile(out.clone()), &AtomicBool::new(false), &|_, _| {});
        *crate::cloud_tts::TEST_PROVIDERS.lock().unwrap() = None;
        *crate::pronunciation::TEST_ENTRIES.lock().unwrap() = None;
        crate::pronunciation::invalidate();
        result.unwrap();
        let requests = seen.lock().unwrap().clone();
        assert_eq!(requests.len(), 3, "one request per paragraph: {requests:?}");
        let said = |word: &str| requests.iter().filter(|r| r.contains(word)).count();
        assert_eq!((said("Erste paragraph"), said("Zweite paragraph")), (1, 1), "the engine's and the voice's entries are used: {requests:?}");
        assert_eq!((said("Second"), said("First"), said("WrongVoice"), said("Third paragraph")), (0, 0, 0, 1), "{requests:?}");
        assert!(requests.iter().all(|r| r.starts_with("POST /v1/audio/speech ") && r.contains("\"voice\":\"am_mock\"")), "{requests:?}");
        let audio = scanmaster_core::audio_export::read_wav(&std::fs::read(&out).unwrap()).unwrap();
        // Three answers of 480 samples at 24 kHz, plus the pauses between paragraphs.
        assert!(audio.samples.len() >= 3 * 480 && audio.sample_rate == 24000, "{} samples at {}", audio.samples.len(), audio.sample_rate);
        let _ = std::fs::remove_file(&out);
    }
}
