//! Audio export - pure, OS-independent halves: WAV (RIFF/PCM) read/write,
//! linear resampling/downmixing, chapter planning, and export option/
//! progress data types. Direct port of `legacy/ScanMaster.Core/Audio/WavCodec.cs`,
//! `ChapterPlanner.cs`, and `AudioExportOptions.cs`. The ffmpeg subprocess
//! encoder is runtime-dependent (external process) and lives in
//! `scanmaster-app::ffmpeg` instead, matching this project's established
//! split (same precedent as `pandoc.rs`'s external-tool pattern).

use crate::{Block, BlockType, Document};

// ── WavCodec ────────────────────────────────────────────────────────────

/// Mono PCM audio as normalised float samples in `[-1, 1]`.
#[derive(Debug, Clone)]
pub struct RenderedAudio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl RenderedAudio {
    pub fn empty(sample_rate: u32) -> Self {
        Self { samples: Vec::new(), sample_rate }
    }

    pub fn duration(&self) -> f64 {
        if self.sample_rate > 0 {
            self.samples.len() as f64 / self.sample_rate as f64
        } else {
            0.0
        }
    }
}

/// The most samples a WAV may hold, or be resampled to (about 1.5 hours of 24 kHz mono).
const MAX_WAV_SAMPLES: usize = 200_000_000;

/// A parsed WAV: interleaved samples as floats, the channel count and the sample rate.
pub struct WavInterleaved {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub sample_rate: u32,
}

/// Parses a RIFF/WAVE byte buffer, checking what it claims: a complete `fmt` chunk, a
/// sample rate and channel count that are not zero, a supported sample format, and sizes
/// that fit the file. Supports 8/16/24/32-bit PCM and 32-bit IEEE float.
pub fn read_wav_interleaved(wav: &[u8]) -> Result<WavInterleaved, String> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("Not a RIFF/WAVE file".to_string());
    }

    let mut format: Option<(u16, u16, u32, u16)> = None; // (audio_format, channels, sample_rate, bits)
    let mut data: Option<&[u8]> = None;

    let mut pos = 12usize;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let chunk_start = pos + 8;
        let chunk_end = chunk_start.saturating_add(size);

        if id == b"fmt " {
            if size < 16 || chunk_end > wav.len() {
                return Err("The WAV's fmt chunk is incomplete".to_string());
            }
            let audio_format = u16::from_le_bytes(wav[chunk_start..chunk_start + 2].try_into().unwrap());
            let channels = u16::from_le_bytes(wav[chunk_start + 2..chunk_start + 4].try_into().unwrap());
            let sample_rate = u32::from_le_bytes(wav[chunk_start + 4..chunk_start + 8].try_into().unwrap());
            let bits = u16::from_le_bytes(wav[chunk_start + 14..chunk_start + 16].try_into().unwrap());
            // WAVE_FORMAT_EXTENSIBLE (0xFFFE) carries the real format in a sub-format; the
            // PCM and float cases here differ only in the sample width, so treat it as PCM.
            format = Some((if audio_format == 0xFFFE { 1 } else { audio_format }, channels, sample_rate, bits));
        } else if id == b"data" {
            data = Some(&wav[chunk_start..chunk_end.min(wav.len())]);
        }

        let next = chunk_end.saturating_add(size & 1); // chunks are word-aligned
        if next <= pos {
            break;
        }
        pos = next.min(wav.len());
    }

    let (audio_format, channels, sample_rate, bits) = format.ok_or("The WAV has no fmt chunk")?;
    if channels == 0 || channels > 32 {
        return Err(format!("Unsupported WAV channel count: {channels}"));
    }
    if sample_rate == 0 {
        return Err("The WAV has a sample rate of zero".to_string());
    }
    if audio_format != 1 && audio_format != 3 {
        return Err(format!("Unsupported WAV format: {audio_format}"));
    }
    if audio_format == 3 && bits != 32 {
        return Err(format!("Unsupported WAV float width: {bits}"));
    }
    let data = data.ok_or("The WAV has no data chunk")?;
    if data.len() / (bits.max(8) as usize / 8) > MAX_WAV_SAMPLES {
        return Err("The WAV is larger than ScanMaster will read".to_string());
    }
    let samples = decode_samples(data, bits, audio_format)?;
    Ok(WavInterleaved { samples, channels: channels as usize, sample_rate })
}

/// Parses a RIFF/WAVE byte buffer into mono float samples (several channels are
/// averaged) - direct port of `WavCodec.Read`, with the checks of `read_wav_interleaved`.
pub fn read_wav(wav: &[u8]) -> Result<RenderedAudio, String> {
    let parsed = read_wav_interleaved(wav)?;
    Ok(RenderedAudio { samples: downmix(&parsed.samples, parsed.channels), sample_rate: parsed.sample_rate })
}

fn decode_samples(data: &[u8], bits: u16, audio_format: u16) -> Result<Vec<f32>, String> {
    match bits {
        8 => Ok(data.iter().map(|&b| (b as f32 - 128.0) / 128.0).collect()),
        16 => Ok(data
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect()),
        24 => Ok(data
            .chunks_exact(3)
            .map(|c| {
                let mut v = (c[0] as i32) | ((c[1] as i32) << 8) | ((c[2] as i32) << 16);
                if v & 0x800000 != 0 {
                    v |= -16777216i32; // sign-extend (0xFF000000)
                }
                v as f32 / 8388608.0
            })
            .collect()),
        32 => Ok(data
            .chunks_exact(4)
            .map(|c| {
                let v = i32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                if audio_format == 3 {
                    f32::from_bits(v as u32)
                } else {
                    v as f32 / 2147483648.0
                }
            })
            .collect()),
        _ => Err(format!("Unsupported WAV bit depth: {bits}")),
    }
}

fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved.chunks_exact(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect()
}

/// Resamples mono float samples (see `audio_resample::try_resample`) - port of `WavCodec.Resample`.
pub fn resample(src: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    crate::audio_resample::resample(src, 1, src_rate, dst_rate)
}

/// Encodes 16-bit mono PCM WAV (RIFF) bytes - direct port of `WavCodec.Write`.
pub fn write_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    write_wav_channels(samples, sample_rate, 1)
}

/// Gives each stretch of `mono` its own place between the left and right speakers: `ranges` are
/// (start sample, end sample, pan from -1.0 left to 1.0 right) and what lies outside them (or is not panned,
/// pan 0) is the same in both. The answer is interleaved stereo, twice as long.
pub fn pan_ranges_to_stereo(mono: &[f32], ranges: &[(usize, usize, f32)]) -> Vec<f32> {
    let mut out = vec![0.0f32; mono.len() * 2];
    for (i, &s) in mono.iter().enumerate() {
        out[i * 2] = s;
        out[i * 2 + 1] = s;
    }
    for &(start, end, pan) in ranges {
        let (start, end) = (start.min(mono.len()), end.min(mono.len()));
        if pan == 0.0 || end <= start {
            continue;
        }
        let panned = crate::audio_resample::pan_mono_to_stereo(&mono[start..end], pan);
        out[start * 2..end * 2].copy_from_slice(&panned);
    }
    out
}

/// Encodes 16-bit PCM WAV bytes from interleaved samples with `channels` channels.
pub fn write_wav_channels(samples: &[f32], sample_rate: u32, channels: usize) -> Vec<u8> {
    let channels = channels.max(1);
    let ch = channels as u32;
    const BITS_PER_SAMPLE: u32 = 16;
    let byte_rate = sample_rate * ch * BITS_PER_SAMPLE / 8;
    let data_size = (samples.len() as u32) * BITS_PER_SAMPLE / 8;

    let mut out = Vec::with_capacity(44 + data_size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_size).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(ch as u16).to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&((ch * BITS_PER_SAMPLE / 8) as u16).to_le_bytes());
    out.extend_from_slice(&(BITS_PER_SAMPLE as u16).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for &s in samples {
        let c = s.clamp(-1.0, 1.0);
        out.extend_from_slice(&((c * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// A buffer of silence at the given sample rate - direct port of
/// `WavCodec.Silence`.
pub fn silence(sample_rate: u32, seconds: f64) -> Vec<f32> {
    vec![0.0; ((sample_rate as f64 * seconds).max(0.0)) as usize]
}

// ── AudioExportOptions ──────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    Mp3,
    M4a,
    M4b,
    Flac,
    Wav,
    Ogg,
}

impl AudioFormat {
    pub fn extension(self) -> &'static str {
        match self {
            AudioFormat::Mp3 => ".mp3",
            AudioFormat::M4a => ".m4a",
            AudioFormat::M4b => ".m4b",
            AudioFormat::Flac => ".flac",
            AudioFormat::Wav => ".wav",
            AudioFormat::Ogg => ".ogg",
        }
    }

    /// True for container formats that carry embedded chapter markers well.
    pub fn supports_chapters(self) -> bool {
        matches!(self, AudioFormat::M4a | AudioFormat::M4b | AudioFormat::Mp3)
    }

    /// WAV needs no encoder; every other format is produced via ffmpeg.
    pub fn needs_ffmpeg(self) -> bool {
        self != AudioFormat::Wav
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioExportPriority {
    VeryLow,
    Low,
    Normal,
    High,
    VeryHigh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSplitMode {
    SeparateFilesByHeading,
    SingleFileWithChapters,
    SingleFile,
    SeparateFilesByPageCount,
}

#[derive(Debug, Clone)]
pub struct AudioExportOptions {
    pub format: AudioFormat,
    pub split_mode: AudioSplitMode,
    pub heading_level: i32,
    pub pages_per_file: i32,
    pub use_per_style_profile: bool,
    pub engine: String,
    pub voice: Option<String>,
    pub rate: i32,
    pub volume: i32,
    pub bitrate: String,
    pub output_path: Option<String>,
    pub output_directory: Option<String>,
    pub base_name: String,
    pub priority: AudioExportPriority,
}

impl Default for AudioExportOptions {
    fn default() -> Self {
        Self {
            format: AudioFormat::Mp3,
            split_mode: AudioSplitMode::SingleFileWithChapters,
            heading_level: 1,
            pages_per_file: 20,
            use_per_style_profile: false,
            engine: "sapi5".to_string(),
            voice: None,
            rate: 0,
            volume: 100,
            bitrate: "128k".to_string(),
            output_path: None,
            output_directory: None,
            base_name: "audiobook".to_string(),
            priority: AudioExportPriority::Normal,
        }
    }
}

/// A contiguous span of the document rendered as one audio unit.
#[derive(Debug, Clone)]
pub struct AudioChapter {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub struct AudioExportProgress {
    pub current: i32,
    pub total: i32,
    pub stage: String,
}

// ── ChapterPlanner ──────────────────────────────────────────────────────

/// Plain text of a block's runs (skips footnote-reference markers) -
/// direct port of `ChapterPlanner.BlockText`.
pub fn block_text(b: &Block) -> String {
    if b.block_kind == BlockType::Image {
        return b.image_alt.clone().unwrap_or_default();
    }
    b.runs.iter().filter(|r| r.note_ref.is_none()).map(|r| r.text.as_str()).collect()
}

/// Whether `text` ends a sentence: `.`, `!`, `?` or an ellipsis, before any
/// closing quotes or brackets.
pub fn ends_sentence(text: &str) -> bool {
    let t = text.trim_end().trim_end_matches(['"', '\'', ')', ']', '\u{2019}', '\u{201D}', '\u{BB}']);
    t.ends_with(['.', '!', '?', '\u{2026}'])
}

/// A table has no runs of its own, so it was skipped as empty and never
/// spoken (a book's table of contents is one). Each row becomes a paragraph
/// of its cells' text, separated by commas, in the order of the document.
fn read_tables_by_row(blocks: &[Block]) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        match &b.table_rows {
            Some(rows) if b.block_kind == BlockType::Table => {
                for row in rows {
                    let cells: Vec<Block> = row
                        .iter()
                        .map(|cell| {
                            let inner = read_tables_by_row(cell);
                            let text = inner.iter().map(block_text).collect::<Vec<_>>().join(" ");
                            Block { runs: vec![crate::Run { text: text.trim().to_string(), ..Default::default() }], ..Default::default() }
                        })
                        .filter(|c| !block_text(c).is_empty())
                        .collect();
                    if cells.is_empty() {
                        continue;
                    }
                    let text = cells.iter().map(block_text).collect::<Vec<_>>().join(", ");
                    // A row ends its own sentence, so the next row is never joined on.
                    let text = if ends_sentence(&text) { text } else { format!("{text}.") };
                    out.push(Block { runs: vec![crate::Run { text, ..Default::default() }], ..Default::default() });
                }
            }
            _ => out.push(b.clone()),
        }
    }
    out
}

/// The blocks to speak, with a paragraph that was split into one block per
/// printed line (text and PDF imports do that) joined back together: a
/// line that doesn't end a sentence runs on into the next line of the
/// same style, across page breaks, with a word hyphenated at the line end
/// rejoined. Spoken a line at a time, every line break became a pause and
/// a fresh start of the voice's intonation in the middle of a sentence.
/// Empty blocks (page breaks) are left out; headings, list items and other
/// kinds are never joined.
pub fn join_wrapped_lines(blocks: &[Block]) -> Vec<Block> {
    let blocks = read_tables_by_row(blocks);
    let blocks = blocks.as_slice();
    let mut out: Vec<Block> = Vec::new();
    // Text of the last block in `out`, when it is a paragraph still open
    // for the next line.
    let mut open: Option<String> = None;
    for b in blocks {
        let text = block_text(b);
        let trimmed = text.trim();
        if trimmed.is_empty() && b.block_kind != BlockType::Image {
            continue;
        }
        let joinable = b.block_kind == BlockType::Paragraph;
        if let (true, Some(prev)) = (joinable, open.as_mut()) {
            let last = out.last().unwrap();
            let next_lower = trimmed.chars().next().is_some_and(|c| c.is_lowercase());
            let prev_trim = prev.trim_end();
            let runs_on = last.style == b.style
                && !ends_sentence(prev_trim)
                && (next_lower || prev_trim.chars().count() >= 40 || prev_trim.ends_with([',', ';', '-', '\u{2013}', '\u{2014}']));
            if runs_on {
                let hyphenated = prev_trim.ends_with('-')
                    && prev_trim.chars().rev().nth(1).is_some_and(|c| c.is_alphabetic())
                    && next_lower;
                let joined = if hyphenated {
                    format!("{}{}", prev_trim.trim_end_matches('-'), trimmed)
                } else {
                    format!("{prev_trim} {trimmed}")
                };
                *prev = joined;
                // The runs are kept (a speaker's character style, say), with
                // the line break made a space - or, for a hyphenated word,
                // the hyphen taken out.
                let last = out.last_mut().unwrap();
                while last.runs.last().is_some_and(|r| r.text.trim().is_empty()) {
                    last.runs.pop();
                }
                if let Some(r) = last.runs.last_mut() {
                    let t = r.text.trim_end().to_string();
                    r.text = if hyphenated { t.trim_end_matches('-').to_string() } else { t };
                }
                if !hyphenated {
                    // In the speaker's style when the line break falls inside
                    // what one speaker says, so it stays one stretch.
                    let before = last.runs.last().and_then(|r| r.char_style.clone());
                    let after = b.runs.iter().find(|r| !r.text.trim().is_empty()).and_then(|r| r.char_style.clone());
                    let char_style = if before == after { before } else { None };
                    last.runs.push(crate::Run { text: " ".into(), char_style, ..Default::default() });
                }
                let mut first = true;
                for r in &b.runs {
                    let mut r = r.clone();
                    if first {
                        r.text = r.text.trim_start().to_string();
                        if r.text.is_empty() {
                            continue;
                        }
                        first = false;
                    }
                    last.runs.push(r);
                }
                continue;
            }
        }
        out.push(b.clone());
        open = joinable.then(|| trimmed.to_string());
    }
    out
}

/// Groups all document blocks (across pages) into chapters, splitting at
/// every heading whose level is `<= heading_level`. Content preceding the
/// first such heading becomes an "Intro" chapter - direct port of
/// `ChapterPlanner.Plan`.
pub fn plan_chapters(doc: &Document, heading_level: i32) -> Vec<AudioChapter> {
    let blocks: Vec<Block> = doc.pages.iter().flat_map(|p| p.blocks.iter().cloned()).collect();
    let mut chapters = Vec::new();

    let mut current_title = "Intro".to_string();
    let mut current: Vec<Block> = Vec::new();

    for b in blocks.iter() {
        let is_chapter_heading = b.block_kind == BlockType::Heading && b.level <= heading_level;
        if is_chapter_heading {
            if !current.is_empty() {
                chapters.push(AudioChapter { title: current_title.clone(), blocks: std::mem::take(&mut current) });
            }
            current_title = block_text(b).trim().to_string();
            if current_title.is_empty() {
                current_title = format!("Chapter {}", chapters.len() + 1);
            }
        }
        current.push(b.clone());
    }
    if !current.is_empty() {
        chapters.push(AudioChapter { title: current_title, blocks: current });
    }

    if chapters.is_empty() {
        chapters.push(AudioChapter { title: "Audiobook".to_string(), blocks });
    }
    chapters
}

/// The whole document as a single chapter (SingleFile mode) - direct port
/// of `ChapterPlanner.Single`.
pub fn single_chapter(doc: &Document, title: &str) -> Vec<AudioChapter> {
    vec![AudioChapter {
        title: title.to_string(),
        blocks: doc.pages.iter().flat_map(|p| p.blocks.iter().cloned()).collect(),
    }]
}

/// Groups pages into fixed-size chunks, independent of heading structure -
/// direct port of `ChapterPlanner.PlanByPageCount`.
pub fn plan_chapters_by_page_count(doc: &Document, pages_per_file: usize) -> Vec<AudioChapter> {
    let pages_per_file = pages_per_file.max(1);
    let mut chapters = Vec::new();
    let total_pages = doc.pages.len();
    let mut i = 0;
    while i < total_pages {
        let end = (i + pages_per_file).min(total_pages);
        let blocks: Vec<Block> = doc.pages[i..end].iter().flat_map(|p| p.blocks.iter().cloned()).collect();
        let (first, last) = (i + 1, end);
        let title = if first == last { format!("Page {first}") } else { format!("Pages {first}-{last}") };
        chapters.push(AudioChapter { title, blocks });
        i += pages_per_file;
    }
    if chapters.is_empty() {
        chapters.push(AudioChapter {
            title: "Audiobook".to_string(),
            blocks: doc.pages.iter().flat_map(|p| p.blocks.iter().cloned()).collect(),
        });
    }
    chapters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_lines_keep_character_styles() {
        let run = |t: &str, cs: Option<&str>| crate::Run { text: t.into(), char_style: cs.map(str::to_string), ..Default::default() };
        let para = |runs: Vec<crate::Run>| Block { block_kind: BlockType::Paragraph, style: "Normal".into(), runs, ..Default::default() };
        let blocks = vec![
            para(vec![run("The two friends met at the gate and ", None), run("\"Hello there,", Some("Speaker 1"))]),
            para(vec![run("Bob,\" ", Some("Speaker 1")), run("said Alice.", None)]),
        ];
        let joined = join_wrapped_lines(&blocks);
        assert_eq!(joined.len(), 1);
        assert_eq!(block_text(&joined[0]), "The two friends met at the gate and \"Hello there, Bob,\" said Alice.");
        let speaker: String = joined[0].runs.iter().filter(|r| r.char_style.as_deref() == Some("Speaker 1")).map(|r| r.text.as_str()).collect();
        assert_eq!(speaker, "\"Hello there, Bob,\" ");
    }

    #[test]
    fn a_table_is_spoken_row_by_row() {
        let para = |t: &str| Block { block_kind: BlockType::Paragraph, style: "Normal".into(), runs: vec![crate::Run { text: t.into(), ..Default::default() }], ..Default::default() };
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![
                vec![vec![para("CHAPTER ONE")], vec![para("Wings of the Brave")]],
                vec![vec![para("CHAPTER TWO")], vec![para("A Present from Satan")]],
            ]),
            ..Default::default()
        };
        let texts: Vec<String> = join_wrapped_lines(&[para("Contents"), table]).iter().map(block_text).collect();
        assert_eq!(texts, vec!["Contents", "CHAPTER ONE, Wings of the Brave.", "CHAPTER TWO, A Present from Satan."]);
    }

    #[test]
    fn wrapped_lines_join_back_into_sentences() {
        let para = |t: &str| Block { block_kind: BlockType::Paragraph, style: "Normal".into(), runs: vec![crate::Run { text: t.into(), ..Default::default() }], ..Default::default() };
        let blocks = vec![
            para("CHAPTER ONE"),
            para("It was a bright cold day in April, and the clocks were"),
            Block { block_kind: BlockType::Break, break_type: "page".into(), ..Default::default() },
            para("striking thirteen. Winston Smith, his chin nuzzled into his"),
            para("breast in an effort to escape the vile wind, slipped quick-"),
            para("ly through the glass doors."),
            para("Next paragraph starts here."),
            Block { block_kind: BlockType::Heading, level: 2, style: "Heading 2".into(), runs: vec![crate::Run { text: "Part".into(), ..Default::default() }], ..Default::default() },
        ];
        let texts: Vec<String> = join_wrapped_lines(&blocks).iter().map(block_text).collect();
        assert_eq!(texts, vec![
            "CHAPTER ONE".to_string(),
            "It was a bright cold day in April, and the clocks were striking thirteen. Winston Smith, his chin nuzzled into his breast in an effort to escape the vile wind, slipped quickly through the glass doors.".to_string(),
            "Next paragraph starts here.".to_string(),
            "Part".to_string(),
        ]);
        assert!(ends_sentence("He said \"stop.\""));
        assert!(!ends_sentence("and then"));
    }

    #[test]
    fn write_then_read_wav_round_trips_within_16_bit_quantization() {
        let samples = vec![0.0f32, 0.5, -0.5, 1.0, -1.0];
        let wav = write_wav(&samples, 22050);
        let read = read_wav(&wav).unwrap();
        assert_eq!(read.sample_rate, 22050);
        assert_eq!(read.samples.len(), samples.len());
        for (a, b) in samples.iter().zip(read.samples.iter()) {
            assert!((a - b).abs() < 0.001, "expected {a}, got {b}");
        }
    }

    #[test]
    fn read_wav_rejects_non_riff_data() {
        assert!(read_wav(b"not a wav file").is_err());
    }

    #[test]
    fn resample_same_rate_is_a_no_op() {
        let s = vec![1.0, 2.0, 3.0];
        assert_eq!(resample(&s, 44100, 44100), s);
    }

    #[test]
    fn resample_changes_length_proportionally() {
        let s = vec![0.0; 1000];
        let out = resample(&s, 22050, 44100);
        assert_eq!(out.len(), 2000);
    }

    #[test]
    fn silence_produces_the_right_sample_count() {
        let s = silence(24000, 0.5);
        assert_eq!(s.len(), 12000);
        assert!(s.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn format_extension_and_ffmpeg_need_match_c_sharp_original() {
        assert_eq!(AudioFormat::Mp3.extension(), ".mp3");
        assert!(!AudioFormat::Wav.needs_ffmpeg());
        assert!(AudioFormat::Mp3.needs_ffmpeg());
        assert!(AudioFormat::M4b.supports_chapters());
        assert!(!AudioFormat::Flac.supports_chapters());
    }

    fn doc_with_headings() -> Document {
        use crate::{Block, BlockType, Page, Run};
        let mk_block = |block_kind: BlockType, level: i32, text: &str| Block {
            block_kind,
            level,
            runs: vec![Run { text: text.to_string(), ..Default::default() }],
            ..Default::default()
        };
        let mut doc = Document::default();
        doc.pages.push(Page {
            blocks: vec![
                mk_block(BlockType::Paragraph, 0, "intro text"),
                mk_block(BlockType::Heading, 1, "Chapter One"),
                mk_block(BlockType::Paragraph, 0, "chapter one body"),
                mk_block(BlockType::Heading, 2, "Sub-heading"),
                mk_block(BlockType::Paragraph, 0, "still chapter one"),
                mk_block(BlockType::Heading, 1, "Chapter Two"),
                mk_block(BlockType::Paragraph, 0, "chapter two body"),
            ],
            ..Default::default()
        });
        doc
    }

    #[test]
    fn plan_chapters_splits_at_the_chosen_heading_level_only() {
        let doc = doc_with_headings();
        let chapters = plan_chapters(&doc, 1);
        assert_eq!(chapters.len(), 3, "{:?}", chapters.iter().map(|c| &c.title).collect::<Vec<_>>());
        assert_eq!(chapters[0].title, "Intro");
        assert_eq!(chapters[1].title, "Chapter One");
        assert_eq!(chapters[2].title, "Chapter Two");
        // The level-2 sub-heading stays inside "Chapter One" since
        // heading_level=1 only splits at level-1 headings.
        assert_eq!(chapters[1].blocks.len(), 4);
    }

    #[test]
    fn plan_chapters_with_no_headings_produces_one_intro_chapter() {
        // Direct port of the C# original's real behavior, verified by
        // reading ChapterPlanner.Plan itself rather than assumed: content
        // preceding the first chapter-level heading is titled "Intro", and
        // since that's still a non-empty chapter, the chapters.Count==0
        // "Audiobook" fallback never actually triggers here - it only
        // fires for a truly EMPTY document (zero blocks at all).
        use crate::{Block, BlockType, Page, Run};
        let mut doc = Document::default();
        doc.pages.push(Page {
            blocks: vec![Block {
                block_kind: BlockType::Paragraph,
                runs: vec![Run { text: "just text".to_string(), ..Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        });
        let chapters = plan_chapters(&doc, 1);
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].title, "Intro");
    }

    #[test]
    fn plan_chapters_of_a_truly_empty_document_falls_back_to_audiobook() {
        let doc = Document::default(); // zero pages, zero blocks
        let chapters = plan_chapters(&doc, 1);
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].title, "Audiobook");
    }

    #[test]
    fn plan_chapters_by_page_count_groups_fixed_size_chunks() {
        use crate::Page;
        let mut doc = Document::default();
        for _ in 0..5 {
            doc.pages.push(Page::default());
        }
        let chapters = plan_chapters_by_page_count(&doc, 2);
        assert_eq!(chapters.len(), 3);
        assert_eq!(chapters[0].title, "Pages 1-2");
        assert_eq!(chapters[1].title, "Pages 3-4");
        assert_eq!(chapters[2].title, "Page 5");
    }

    #[test]
    fn block_text_skips_note_ref_runs() {
        use crate::Run;
        let b = Block {
            block_kind: BlockType::Paragraph,
            runs: vec![
                Run { text: "Hello".to_string(), ..Default::default() },
                Run { text: "1".to_string(), note_ref: Some("fn1".to_string()), ..Default::default() },
                Run { text: " world".to_string(), ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(block_text(&b), "Hello world");
    }

    fn wav_with(fmt: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = b"RIFF".to_vec();
        let body_len = 4 + 8 + fmt.len() + 8 + data.len();
        out.extend_from_slice(&(body_len as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        out.extend_from_slice(fmt);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    fn fmt16(format: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(&format.to_le_bytes());
        f.extend_from_slice(&channels.to_le_bytes());
        f.extend_from_slice(&rate.to_le_bytes());
        f.extend_from_slice(&(rate * channels as u32 * bits as u32 / 8).to_le_bytes());
        f.extend_from_slice(&(channels * bits / 8).to_le_bytes());
        f.extend_from_slice(&bits.to_le_bytes());
        f
    }

    /// Real bug this guards against: playback read the `fmt` fields without checking the chunk
    /// was 16 bytes long, so a short one panicked or read someone else's bytes.
    #[test]
    fn wav_with_a_short_or_missing_fmt_chunk_is_refused() {
        assert!(read_wav(&wav_with(&[1, 0, 1, 0], &[0, 0])).is_err());
        let mut no_fmt = b"RIFF".to_vec();
        no_fmt.extend_from_slice(&12u32.to_le_bytes());
        no_fmt.extend_from_slice(b"WAVEdata");
        no_fmt.extend_from_slice(&0u32.to_le_bytes());
        assert!(read_wav(&no_fmt).is_err());
    }

    #[test]
    fn wav_with_a_zero_rate_zero_channels_or_unknown_format_is_refused() {
        assert!(read_wav(&wav_with(&fmt16(1, 1, 0, 16), &[0, 0])).is_err());
        assert!(read_wav(&wav_with(&fmt16(1, 0, 24000, 16), &[0, 0])).is_err());
        assert!(read_wav(&wav_with(&fmt16(2, 1, 24000, 16), &[0, 0])).is_err(), "ADPCM is not supported");
        assert!(read_wav(&wav_with(&fmt16(1, 1, 24000, 12), &[0, 0])).is_err());
    }

    #[test]
    fn stereo_is_averaged_to_mono_and_other_widths_are_read() {
        // Left full scale, right silent -> half.
        let stereo = wav_with(&fmt16(1, 2, 16000, 16), &[0xFF, 0x7F, 0, 0]);
        let audio = read_wav(&stereo).unwrap();
        assert_eq!((audio.samples.len(), audio.sample_rate), (1, 16000));
        assert!((audio.samples[0] - 0.5).abs() < 0.001, "{}", audio.samples[0]);
        let interleaved = read_wav_interleaved(&stereo).unwrap();
        assert_eq!((interleaved.channels, interleaved.samples.len()), (2, 2));
        // 24-bit.
        let w24 = wav_with(&fmt16(1, 1, 8000, 24), &[0, 0, 0x40]);
        assert!((read_wav(&w24).unwrap().samples[0] - 0.5).abs() < 0.001);
        // A data chunk that claims more than the file holds is cut to what is there.
        let mut truncated = wav_with(&fmt16(1, 1, 8000, 16), &[0, 0, 0, 0]);
        let len = truncated.len();
        truncated[len - 8..len - 4].copy_from_slice(&0x7FFF_FFF0u32.to_le_bytes());
        assert_eq!(read_wav(&truncated).unwrap().samples.len(), 2);
    }

    #[test]
    fn resampling_with_a_zero_rate_does_not_panic() {
        assert_eq!(resample(&[0.1, 0.2], 0, 8000), vec![0.1, 0.2]);
        assert_eq!(resample(&[0.1, 0.2], 8000, 0), vec![0.1, 0.2]);
        assert!(crate::audio_resample::try_resample(&[0.1], 1, 0, 8000).is_err());
        assert!(crate::audio_resample::try_resample(&[0.1], 0, 8000, 16000).is_err());
    }

    #[test]
    fn a_huge_resampled_output_is_refused() {
        // 1 sample/s to 4 billion Hz would be an absurd output.
        assert!(crate::audio_resample::try_resample(&vec![0.0; 1000], 1, 1, u32::MAX).is_err());
    }

    /// Real gap this guards against: no filter before downsampling, so a tone above the new top
    /// frequency came back as a loud tone in the audible range.
    #[test]
    fn downsampling_attenuates_a_tone_above_the_new_top_frequency() {
        let rate = 48_000u32;
        let tone: Vec<f32> = (0..9600).map(|i| (2.0 * std::f32::consts::PI * 20_000.0 * i as f32 / rate as f32).sin()).collect();
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        let down = crate::audio_resample::try_resample(&tone, 1, rate, 16_000).unwrap();
        assert!(rms(&down) < 0.35 * rms(&tone), "the 20 kHz tone folded back at {} of its level", rms(&down) / rms(&tone));
        // A tone that fits is kept.
        let low: Vec<f32> = (0..9600).map(|i| (2.0 * std::f32::consts::PI * 500.0 * i as f32 / rate as f32).sin()).collect();
        let kept = crate::audio_resample::try_resample(&low, 1, rate, 16_000).unwrap();
        assert!(rms(&kept) > 0.9 * rms(&low));
    }

    #[test]
    fn panned_stretches_get_their_own_place_between_the_speakers() {
        let mono = vec![0.5f32; 8];
        let stereo = pan_ranges_to_stereo(&mono, &[(2, 4, -1.0), (4, 6, 1.0), (6, 8, 0.0)]);
        assert_eq!(stereo.len(), 16);
        // Not panned: the same in both.
        assert_eq!((stereo[0], stereo[1]), (0.5, 0.5));
        // All left: nothing in the right.
        assert!(stereo[4] > 0.49 && stereo[5].abs() < 1e-6, "{:?}", &stereo[4..6]);
        // All right: nothing in the left.
        assert!(stereo[8].abs() < 1e-6 && stereo[9] > 0.49, "{:?}", &stereo[8..10]);
        // Pan 0 inside a range keeps both equal.
        assert_eq!((stereo[12], stereo[13]), (0.5, 0.5));
        // A range past the end is ignored, not a crash.
        assert_eq!(pan_ranges_to_stereo(&mono, &[(6, 100, 1.0)]).len(), 16);
    }

    #[test]
    fn a_stereo_wav_has_two_channels_and_reads_back() {
        let stereo = vec![0.25f32, -0.25, 0.5, -0.5];
        let wav = write_wav_channels(&stereo, 22050, 2);
        let read = read_wav_interleaved(&wav).unwrap();
        assert_eq!((read.channels, read.sample_rate, read.samples.len()), (2, 22050, 4));
        assert!((read.samples[2] - 0.5).abs() < 0.001 && (read.samples[3] + 0.5).abs() < 0.001);
        assert_eq!(read_wav_interleaved(&write_wav(&[0.1, 0.2], 8000)).unwrap().channels, 1);
    }
}
