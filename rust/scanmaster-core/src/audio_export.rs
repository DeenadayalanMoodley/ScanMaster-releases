//! Audio export - pure, OS-independent halves: WAV (RIFF/PCM) read/write,
//! linear resampling/downmixing, chapter planning, and export option/
//! progress data types. Direct port of `ScanMaster.Core/Audio/WavCodec.cs`,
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

/// Parses a RIFF/WAVE byte buffer into mono float samples. Supports
/// 8/16/24/32-bit PCM and 32-bit IEEE float; stereo is down-mixed - direct
/// port of `WavCodec.Read`.
pub fn read_wav(wav: &[u8]) -> Result<RenderedAudio, String> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("Not a RIFF/WAVE file".to_string());
    }

    let (mut channels, mut sample_rate, mut bits, mut audio_format) = (1u16, 24000u32, 16u16, 1u16);
    let mut data: &[u8] = &[];

    let mut pos = 12usize;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let chunk_start = pos + 8;
        let next = chunk_start + size + (size & 1); // chunks are word-aligned

        if id == b"fmt " && chunk_start + 16 <= wav.len() {
            audio_format = u16::from_le_bytes(wav[chunk_start..chunk_start + 2].try_into().unwrap());
            channels = u16::from_le_bytes(wav[chunk_start + 2..chunk_start + 4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(wav[chunk_start + 4..chunk_start + 8].try_into().unwrap());
            bits = u16::from_le_bytes(wav[chunk_start + 14..chunk_start + 16].try_into().unwrap());
        } else if id == b"data" {
            let end = (chunk_start + size).min(wav.len());
            data = &wav[chunk_start..end];
        }

        if next <= pos {
            break;
        }
        pos = next.min(wav.len());
    }

    let channels = channels.max(1) as usize;
    let interleaved = decode_samples(data, bits, audio_format)?;
    let mono = downmix(&interleaved, channels);
    Ok(RenderedAudio { samples: mono, sample_rate })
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

/// Linear-interpolation resample of mono float samples - direct port of
/// `WavCodec.Resample`.
pub fn resample(src: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if src_rate == dst_rate || src.is_empty() {
        return src.to_vec();
    }
    let out_len = (src.len() as u64 * dst_rate as u64 / src_rate as u64) as usize;
    let ratio = src_rate as f64 / dst_rate as f64;
    let mut out = vec![0.0f32; out_len];
    for (i, dst) in out.iter_mut().enumerate() {
        let pos = i as f64 * ratio;
        let i0 = pos as usize;
        let i1 = (i0 + 1).min(src.len() - 1);
        let frac = (pos - i0 as f64) as f32;
        let i0 = i0.min(src.len() - 1);
        *dst = src[i0] + (src[i1] - src[i0]) * frac;
    }
    out
}

/// Encodes 16-bit mono PCM WAV (RIFF) bytes - direct port of `WavCodec.Write`.
pub fn write_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    const CHANNELS: u32 = 1;
    const BITS_PER_SAMPLE: u32 = 16;
    let byte_rate = sample_rate * CHANNELS * BITS_PER_SAMPLE / 8;
    let data_size = (samples.len() as u32) * BITS_PER_SAMPLE / 8;

    let mut out = Vec::with_capacity(44 + data_size as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_size).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(CHANNELS as u16).to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&((CHANNELS * BITS_PER_SAMPLE / 8) as u16).to_le_bytes());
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

/// The blocks to speak, with a paragraph that was split into one block per
/// printed line (text and PDF imports do that) joined back together: a
/// line that doesn't end a sentence runs on into the next line of the
/// same style, across page breaks, with a word hyphenated at the line end
/// rejoined. Spoken a line at a time, every line break became a pause and
/// a fresh start of the voice's intonation in the middle of a sentence.
/// Empty blocks (page breaks) are left out; headings, list items and other
/// kinds are never joined.
pub fn join_wrapped_lines(blocks: &[Block]) -> Vec<Block> {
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
}
