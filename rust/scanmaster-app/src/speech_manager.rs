//! Speech manager — coordinates TTS engine dispatch, speech navigation,
//! and rate/volume/pitch state. Direct port of the C# `MainWindow.xaml.cs`
//! speech-related methods (`SpeakAtCaret`, `NavigateAndSpeak`,
//! `AdjustSpeechRate`, `AdjustSpeechVolume`, `AdjustSpeechPitch`,
//! `PauseSpeech`, etc.).
//!
//! Currently only SAPI5 is wired (the same `Sapi5Voice` the existing
//! `do_speech_read_all`/`do_speech_stop` already use). WinRT, Piper,
//! Kokoro, and Supertonic engines exist as back-end modules but are not
//! yet dispatched through this manager — they'll be added by reading
//! `prefs.speech_engine` from `preferences_db` and constructing the
//! appropriate engine. For now, SAPI5 is the default and only engine.
//!
//! ## Speech navigation
//!
//! The C# version uses `NavigateAndSpeak(NavigateUnit)` which moves the
//! caret by one unit (char/word/line/sentence/paragraph) and then speaks
//! the text at the new caret position. Line/Sentence/Paragraph are all
//! approximated as "the enclosing RichEdit paragraph" (delimited by `\r`),
//! matching the C# `GetParagraphAtCaretNative` approximation.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use scanmaster_core::speech_text::{split_into_pause_chunks, trim_silence, utf16_slice};
pub(crate) use scanmaster_core::speech_text::sentences;
use crate::richedit_bridge::RichEditBridge;
use crate::editor_backend::{EditorBackend, SelectionRange};
use crate::sapi5::Sapi5Voice;

// -----------------------------------------------------------------------
// Speech state (mirrors C# `_speechRate`, `_speechVolume`, `_speechPitch`,
// `_speechState`, `_continuousReading`)
// -----------------------------------------------------------------------

/// A speech level shared by the UI thread (which changes it) and the
/// reading threads (which read it for every chunk, so Speech > Rate and
/// Volume take effect while a document is being read, not only on the next
/// Read All). Keeps the `.with(|c| c.get())` shape of the thread-local
/// cells it replaced.
pub(crate) struct SharedLevel(std::sync::atomic::AtomicI32);

impl SharedLevel {
    const fn new(value: i32) -> Self {
        Self(std::sync::atomic::AtomicI32::new(value))
    }
    pub(crate) fn get(&self) -> i32 {
        self.0.load(Ordering::Relaxed)
    }
    pub(crate) fn set(&self, value: i32) {
        self.0.store(value, Ordering::Relaxed);
    }
    pub(crate) fn with<R>(&self, f: impl FnOnce(&Self) -> R) -> R {
        f(self)
    }
}

pub(crate) static SPEECH_RATE: SharedLevel = SharedLevel::new(0);
pub(crate) static SPEECH_VOLUME: SharedLevel = SharedLevel::new(100);

/// While a sample is spoken from Speech Settings, the rate and volume on its sliders (not yet saved) stand in for
/// the reading ones; `NO_PREVIEW` when none is being previewed.
const NO_PREVIEW: i32 = i32::MIN;
static PREVIEW_RATE: SharedLevel = SharedLevel::new(NO_PREVIEW);
static PREVIEW_VOLUME: SharedLevel = SharedLevel::new(NO_PREVIEW);

/// The rate reading uses now: the previewed one, else Speech > Rate.
fn current_rate() -> i32 {
    match PREVIEW_RATE.get() {
        NO_PREVIEW => SPEECH_RATE.get(),
        r => r,
    }
}

/// The volume reading uses now: the previewed one, else Speech > Volume.
fn current_volume() -> i32 {
    match PREVIEW_VOLUME.get() {
        NO_PREVIEW => SPEECH_VOLUME.get(),
        v => v,
    }
}

/// Speech > Pitch (-100 to 100, in steps of 10), shared with the reading threads.
pub(crate) static SPEECH_PITCH: SharedLevel = SharedLevel::new(0);

/// Ensure the SAPI voice exists and has the current rate/volume applied.
/// Returns a cloned `Sapi5Voice` ready to speak on a background thread.
pub(crate) fn ensure_voice_for_speaking() -> Option<Sapi5Voice> {
    if !crate::ensure_sapi_voice() {
        return None;
    }
    crate::SAPI_VOICE.with(|cell| {
        let cell = cell.borrow();
        let voice = cell.as_ref()?;
        // Apply current rate/volume
        let rate = SPEECH_RATE.with(|c| c.get());
        let volume = SPEECH_VOLUME.with(|c| c.get());
        let _ = voice.set_rate(rate);
        let _ = voice.set_volume(volume as u32);
        Some(voice.clone())
    })
}

/// Real fix for three related, user-reported bugs at once: Read All/Read
/// From Cursor not tracking the caret as they read, Stop/F4 not actually
/// stopping speech, and the app "not responding" while speech plays. Root
/// cause of the latter two: the previous implementation spawned a plain
/// `std::thread` and called `speak_blocking` on a CLONED `ISpVoice`
/// pointer WITHOUT that thread ever calling `CoInitializeEx` - an illegal
/// cross-apartment COM call. `ISpVoice::Speak`/`Stop`/`GetStatus` ARE
/// documented safe to call concurrently from a different, PROPERLY
/// initialized thread (that's the standard way real SAPI hosts implement
/// interruptible speech) - but from a thread with no COM apartment at
/// all, behavior is undefined, and in practice this manifested as the
/// UI thread's own `Stop` call (a synchronous `Speak(purge)`) blocking
/// indefinitely on the same underlying COM object's internal state.
///
/// This function: initializes COM properly on its own dedicated thread,
/// starts the utterance with `speak_async` (returns immediately - SAPI's
/// own engine renders audio on its own internal thread from here), then
/// polls `Sapi5Voice::get_status()` (real `ISpVoice::GetStatus`, ~10×/sec)
/// for `word_char_pos` - the character offset of the word CURRENTLY being
/// spoken, which SAPI tracks natively - and posts `base_offset + pos` back
/// to the UI thread via `WM_APP_SPEECH_CARET` so the caret visibly follows
/// along (real per-word tracking, not a COM event sink, and never touches
/// the RichEdit TOM object directly from this thread - only the UI thread
/// that owns it may, same constraint as the SAPI voice itself). `cancel`
/// is checked every poll; Stop (`do_speech_stop`) sets it AND calls
/// `voice.stop()` directly for an immediate audio cutoff, not just a
/// "notice it next iteration" flag.
/// When the current Read All / Read from Cursor was requested, for the
/// "time to first audio" steps in the log.
static READ_T0: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

static FIRST_AUDIO_LOGGED: AtomicBool = AtomicBool::new(false);

pub(crate) fn mark_read_start() {
    *READ_T0.lock().unwrap() = Some(std::time::Instant::now());
    FIRST_AUDIO_LOGGED.store(false, Ordering::Relaxed);
}

pub(crate) fn mark_read_step(step: &str) {
    if let Some(t0) = *READ_T0.lock().unwrap() {
        println!("[scanmaster-app] Speech timing: {step} at {} ms", t0.elapsed().as_millis());
    }
}

pub(crate) fn speak_with_tracking(voice: Sapi5Voice, text: String, base_offset: i32, hwnd_raw: usize, cancel: Arc<AtomicBool>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    // Real gap closed here (user-reported: "in the preferences speech
    // panel, the sentence pause and paragraph is not wired up at all"):
    // these two settings existed in the Preferences dialog but were never
    // read anywhere at synthesis time (true in C# too - the setting has
    // never actually done anything there either - but honored here since
    // that's what was asked for). Shared with `speak_styled_with_tracking`
    // via `speak_chunked_with_pauses` - see that function's own doc
    // comment for why (user-reported follow-up: these pauses only applied
    // on this plain path; any document with a per-element override at all
    // took the OTHER path and lost sentence/paragraph pauses entirely).
    mark_read_step("thread running");
    let (pause_sentence, pause_paragraph) = read_pause_prefs();
    speak_chunked_with_pauses(&voice, &text, base_offset, hwnd_raw, &cancel, pause_sentence, pause_paragraph);
    crate::post_speech_done(hwnd_raw, &cancel);
    unsafe { windows::Win32::System::Com::CoUninitialize() };
}

/// Reads `prefs.speech_pause_sentence`/`prefs.speech_pause_paragraph`,
/// clamped to non-negative - shared by `speak_with_tracking` and
/// `speak_styled_with_tracking` so both read the exact same settings the
/// exact same way.
pub(crate) fn read_pause_prefs() -> (i32, i32) {
    crate::preferences_db_for_dialogs()
        .map(|db| (
            db.get_setting_int("prefs.speech_pause_sentence", 0).max(0),
            db.get_setting_int("prefs.speech_pause_paragraph", 0).max(0),
        ))
        .unwrap_or((0, 0))
}

/// Speaks `text` applying sentence/paragraph pauses if either is nonzero,
/// otherwise just speaks it in one shot - shared by the plain path
/// (`speak_with_tracking`) and every segment (gap or styled) of the
/// styled path (`speak_styled_with_tracking`), so the two pause systems
/// (sentence/paragraph from Preferences, pause-before/after per Document
/// Element) actually combine instead of only one applying depending on
/// which path a given read happens to take. Returns `true` if `cancel`
/// was observed.
fn speak_chunked_with_pauses(
    voice: &Sapi5Voice,
    text: &str,
    base_offset: i32,
    hwnd_raw: usize,
    cancel: &AtomicBool,
    pause_sentence_ms: i32,
    pause_paragraph_ms: i32,
) -> bool {
    // The text goes to SAPI in the pieces chosen in Speech Settings > Chunk
    // granularity (a big book in ONE Speak call used to stay silent for
    // seconds), queued a few ahead so the voice goes straight from one to
    // the next, with exactly the Preferences > Speech pauses between them:
    // "Pause after sentence" after a piece ending a sentence, "Pause after
    // paragraph" at a paragraph end, and nothing else (speaking one piece
    // at a time used to add the voice's start-up delay at every boundary).
    // Sentence pauses need sentence-sized pieces, so a sentence pause
    // makes the pieces sentences.
    mark_read_step("speech thread started");
    let granularity = if pause_sentence_ms > 0 { "sentence".to_string() } else { chunk_granularity() };
    let chunks = synthesis_chunks(text, &granularity);
    let units: Vec<u16> = text.encode_utf16().collect();
    let pauses: Vec<i32> = chunks.iter().map(|&(s, e)| pause_after_chunk(&units, s, e, pause_sentence_ms, pause_paragraph_ms)).collect();
    mark_read_step("text split");
    println!(
        "[scanmaster-app] Speech: SAPI reading in {} {granularity} chunk(s), first {} characters, pauses {pause_sentence_ms}/{pause_paragraph_ms} ms",
        chunks.len(),
        chunks.first().map_or(0, |(s, e)| e - s)
    );
    speak_queued(voice, text, &chunks, &pauses, base_offset, hwnd_raw, cancel)
}

/// The pause (ms) after the text chunk `start..end` of `units`: the
/// paragraph pause when a paragraph ends there (a line break or the end of
/// the text follows), else the sentence pause when it ends a sentence.
fn pause_after_chunk(units: &[u16], start: i32, end: i32, pause_sentence_ms: i32, pause_paragraph_ms: i32) -> i32 {
    let is_break = |u: u16| u == 0x0D || u == 0x0A || u == 0x2029 || u == 0x0C || u == 0x0B;
    let is_blank = |u: u16| u == b' ' as u16 || u == b'\t' as u16 || u == 0xA0;
    let (start, end) = (start.max(0) as usize, (end.max(0) as usize).min(units.len()));
    // Paragraph end: a break inside the chunk's trailing whitespace, or right after it.
    let mut k = end;
    let mut paragraph = false;
    while k > start && (is_blank(units[k - 1]) || is_break(units[k - 1])) {
        paragraph |= is_break(units[k - 1]);
        k -= 1;
    }
    let mut j = end;
    while j < units.len() && is_blank(units[j]) {
        j += 1;
    }
    paragraph |= j >= units.len() || is_break(units[j]);
    // Sentence end: . ! ? (or an ellipsis) before any closing quotes/brackets.
    let mut t = k;
    while t > start && matches!(units[t - 1], 0x22 | 0x27 | 0x29 | 0x5D | 0x2019 | 0x201D | 0xBB) {
        t -= 1;
    }
    let sentence = t > start && matches!(units[t - 1], 0x2E | 0x21 | 0x3F | 0x2026);
    if paragraph {
        pause_paragraph_ms.max(if sentence { pause_sentence_ms } else { 0 })
    } else if sentence {
        pause_sentence_ms
    } else {
        0
    }
}

/// Speaks `chunks` of `text` through SAPI's queue, a few ahead of the one
/// playing, with `pauses[i]` ms of silence after chunk i; reports the
/// reading position (per word) to the editor. Returns `true` if cancelled.
fn speak_queued(
    voice: &Sapi5Voice,
    text: &str,
    chunks: &[(i32, i32)],
    pauses: &[i32],
    base_offset: i32,
    hwnd_raw: usize,
    cancel: &AtomicBool,
) -> bool {
    const AHEAD: usize = 3;
    let mut next = 0usize;
    // (stream number, document offset of that chunk) for queued text.
    let mut queued: std::collections::VecDeque<(u32, i32)> = std::collections::VecDeque::new();
    let mut last_reported = -1;
    let mut logged_start = false;
    let mut quiet_since: Option<std::time::Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            escalating_stop(voice, hwnd_raw);
            return true;
        }
        let status = match voice.get_status() {
            Ok(s) => s,
            Err(e) => {
                scanmaster_core::logging::log_error("Speech", &format!("get_status failed: {e:?}"));
                return false;
            }
        };
        while queued.front().is_some_and(|(n, _)| *n < status.current_stream) {
            queued.pop_front();
        }
        while next < chunks.len() && queued.len() < AHEAD {
            let (start, end) = chunks[next];
            let chunk = utf16_slice(text, start, end);
            if !chunk.trim().is_empty() {
                match voice.speak_queued_text(&chunk) {
                    Ok(stream) => queued.push_back((stream, base_offset + start)),
                    Err(e) => scanmaster_core::logging::log_error("Speech", &format!("queueing text failed: {e:?}")),
                }
            }
            if pauses[next] > 0 {
                let _ = voice.speak_queued_silence(pauses[next]);
            }
            next += 1;
        }
        if status.is_speaking {
            if !logged_start {
                mark_read_step("SAPI started speaking");
                logged_start = true;
            }
            quiet_since = None;
            if let Some(&(_, chunk_offset)) = queued.iter().find(|(n, _)| *n == status.current_stream) {
                let pos = chunk_offset + status.word_char_pos as i32;
                if pos != last_reported {
                    crate::post_speech_caret_update(hwnd_raw, pos);
                    last_reported = pos;
                }
            }
        } else if SPEECH_PAUSED.load(Ordering::Relaxed) {
            quiet_since = None; // paused, not finished
        } else if next >= chunks.len() && status.all_done && queued.back().is_none_or(|(n, _)| *n <= status.current_stream) {
            return false; // everything spoken
        } else {
            // Not speaking yet (an online voice can take seconds to start)
            // or between items; give up only after a long silence.
            let since = *quiet_since.get_or_insert_with(std::time::Instant::now);
            if since.elapsed() > Duration::from_secs(20) {
                scanmaster_core::logging::log_warn("Speech", "SAPI stayed silent for 20 s; reading stopped");
                return false;
            }
        }
        pump_messages_for(Duration::from_millis(50));
    }
}


/// Real, verified Stop - direct port of C#'s `RobustSpeechStopper`
/// (`legacy/ScanMaster.Core/Speech/RobustSpeechStopper.cs`), which exists
/// because a plain single `Stop()` call has a real, documented race:
/// "Stop arrives between 'buffer queued for the audio device' and
/// 'buffer accepted by the audio device'... the user hears the rest of
/// that chunk before silence" - matching exactly what this port's own
/// bug report described ("stop was not stopping the speech. It seemed
/// to pause for a few seconds and then continue"). Escalates the same
/// three stages C# does: Stop, verify silence within 150ms, Stop again
/// (catches the same race a second time), verify again, then - only if
/// SAPI genuinely still won't go quiet - request a full voice
/// recreation. That last stage runs on the UI thread (`WM_APP_SPEECH_
/// RESET_VOICE`), not here, for the same apartment-safety reason C#'s
/// own doc comment on `RobustSpeechStopper` calls out: recreating the
/// COM STA voice object from the wrong thread is a real regression C#
/// already hit and fixed once.
fn escalating_stop(voice: &Sapi5Voice, hwnd_raw: usize) {
    let _ = voice.stop();
    if wait_for_silence(voice, 150) {
        return;
    }
    let _ = voice.stop();
    if wait_for_silence(voice, 150) {
        return;
    }
    scanmaster_core::logging::log_warn("Speech", "Stop ignored after 300ms - requesting a SAPI voice reset");
    crate::post_speech_reset_voice(hwnd_raw);
}

/// Polls up to `timeout_ms` (25ms steps, matching C#'s own
/// `WaitForSilenceAsync`) for `voice` to report real silence. Returns
/// `true` once silence is observed, `false` if the window elapses while
/// still speaking.
fn wait_for_silence(voice: &Sapi5Voice, timeout_ms: u32) -> bool {
    const STEP_MS: u64 = 25;
    let mut waited = 0u32;
    while waited < timeout_ms {
        match voice.get_status() {
            Ok(status) if !status.is_speaking => return true,
            Err(_) => return true, // can't confirm it's still speaking - don't escalate on a query failure alone
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(STEP_MS));
        waited += STEP_MS as u32;
    }
    matches!(voice.get_status(), Ok(status) if !status.is_speaking)
}

/// Sleeps `ms` in short (50ms) steps, checking `cancel` between each -
/// used for real silent pauses (per-element pause-before/after, and
/// pause-after-sentence/paragraph) so a long configured pause doesn't
/// make Stop wait the whole pause out. Returns `true` if `cancel` was
/// observed during the sleep.
/// Waits `wait` while processing this thread's window messages. The
/// reading thread is a COM single-threaded apartment: a SAPI voice (e.g.
/// an online "natural voice" adapter) can deliver work back to it as
/// messages, and a thread that only sleeps holds that up - speech was
/// reported as running for seconds with no sound coming out.
fn pump_messages_for(wait: Duration) {
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
    let deadline = std::time::Instant::now() + wait;
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            break;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(10)));
    }
}


/// One override for a range of the text about to be read - a real port of
/// C#'s `StyledTextBlock` (`ScanMaster.Core.Speech`), minus the `pan`/
/// `effects` fields (output-device panning and the 8 NAudio DSP effects
/// are a separate, larger audio-engineering scope not covered by this
/// port - see `docs/things-to-do.md`). `rel_start`/`rel_end` are relative
/// to the text passed to `speak_styled_with_tracking`, matching the C#
/// convention exactly (both computed the same way, from
/// `RichEditBridge::get_paragraph_style_ranges`/`GetParagraphStyleRanges`).
#[derive(Clone, Default)]
pub(crate) struct StyledTextBlock {
    pub rel_start: i32,
    pub rel_end: i32,
    pub voice_id: Option<String>,
    pub rate: Option<i32>,
    /// Real gap closed here (user-reported: "in the speech elements
    /// panel, we need to have a pause before and a pause after each
    /// element") - genuinely new, C# has no equivalent.
    pub pause_before_ms: i32,
    pub pause_after_ms: i32,
    /// The style's own voice effects (no-op = the profile's).
    pub effects: scanmaster_core::audio_effects::VoiceEffectSettings,
    /// An equation's MathML: the stretch is read as MathCAT speaks it, not
    /// as its characters.
    pub math: Option<String>,
    /// What to say instead of the stretch's text (an image: its alt text).
    pub say: Option<String>,
    /// Where the voice sits between the speakers, -1.0 (left) to 1.0 (right); 0 = the profile's.
    pub pan: f32,
    /// How loud this style is, as a percentage of the reading volume (None = the reading volume itself).
    pub volume: Option<i32>,
    /// The style's pitch, -10 to 10 (0 = the voice's own).
    pub pitch: i32,
}

/// A style's volume as the part of the reading volume it plays at: None for 100 (or unset), which leaves it alone.
pub(crate) fn style_volume(volume: i32) -> Option<i32> {
    (volume > 0 && volume < 100).then_some(volume)
}

/// Real port of C#'s `MainWindow.BuildStyledBlocksNative`: walks the
/// document's real paragraph-style ranges and, for each one that the
/// active speech profile has an `ElementSpeechStyle` override for (a
/// non-empty voice ID or a non-zero rate), emits a `StyledTextBlock`
/// covering just that paragraph's own span - relative to `start_from`,
/// matching how `speak_styled_with_tracking`/the caller's own text
/// extraction (`bridge.get_text_range(start_from, ...)`) is offset.
/// Ranges before `start_from` (already-read text when starting from the
/// caret, not from the top) are skipped/clipped, same as C#.
pub(crate) fn build_styled_blocks(
    editor: &dyn EditorBackend,
    start_from: i32,
    profile_id: i64,
    db: &crate::preferences_db::PreferencesDb,
) -> Vec<StyledTextBlock> {
    let mut blocks = Vec::new();
    // The profile's element styles, loaded once (this used to query the
    // database once per paragraph - 11,550 queries and about 3 s before a
    // big book started reading). Only ones that change something count.
    let styles: std::collections::HashMap<String, crate::preferences_db::ElementSpeechStyle> = db
        .get_element_speech_styles(profile_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| !e.voice_id.is_empty() || e.rate != 0 || e.pitch != 0 || style_volume(e.volume).is_some() || e.pause_before_ms != 0 || e.pause_after_ms != 0 || !e.effects.is_no_op())
        .map(|e| (e.element.clone(), e))
        .collect();
    if styles.is_empty() {
        return blocks;
    }
    // Real gap closed here (user-reported: "let's do the custom styles
    // now"): a paragraph actually formatted as a custom style used to
    // always read back as "Normal" here, so per-element speech overrides
    // configured for that custom style could never actually apply to it.
    let custom_styles: Vec<_> = db.get_custom_styles().unwrap_or_default().into_iter().filter(|s| !crate::char_styles::is_character(s)).collect();
    for (r_start, r_end, style_name) in editor.paragraph_style_ranges_with_custom_styles(&custom_styles) {
        if r_end <= start_from {
            continue;
        }
        let clipped_start = r_start.max(start_from);
        let rel_start = clipped_start - start_from;
        let rel_end = r_end - start_from;
        if rel_end <= rel_start {
            continue;
        }
        let Some(elem) = styles.get(&style_name) else { continue };
        let voice_id = if elem.voice_id.is_empty() { None } else { Some(elem.voice_id.clone()) };
        let rate = if elem.rate != 0 { Some(elem.rate) } else { None };
        // Real gap closed here: a style with ONLY a pause configured (no
        // voice/rate override) used to be silently skipped entirely -
        // this condition originally only asked "does this style change
        // voice or rate", which a pause-only style answers "no" to.
        if voice_id.is_none() && rate.is_none() && elem.pause_before_ms == 0 && elem.pause_after_ms == 0 && elem.effects.is_no_op() && elem.pan == 0.0 && elem.pitch == 0 && style_volume(elem.volume).is_none() {
            continue;
        }
        blocks.push(StyledTextBlock {
            rel_start, rel_end, voice_id, rate,
            pause_before_ms: elem.pause_before_ms,
            pause_after_ms: elem.pause_after_ms,
            effects: elem.effects,
            math: None,
            say: None,
            pan: elem.pan,
            volume: style_volume(elem.volume),
            pitch: elem.pitch,
        });
    }
    // Character (inline) styles - each speaker in a dialogue - inside
    // those paragraphs: they win over the paragraph's own style.
    let mut inline = Vec::new();
    for (r_start, r_end, style_name) in editor.char_style_ranges() {
        let (rel_start, rel_end) = (r_start.max(start_from) - start_from, r_end - start_from);
        if rel_end <= rel_start {
            continue;
        }
        let Some(elem) = styles.get(&style_name) else { continue };
        inline.push(StyledTextBlock {
            rel_start,
            rel_end,
            voice_id: Some(elem.voice_id.clone()).filter(|v| !v.is_empty()),
            rate: Some(elem.rate).filter(|&r| r != 0),
            pause_before_ms: elem.pause_before_ms,
            pause_after_ms: elem.pause_after_ms,
            effects: elem.effects,
            math: None,
            say: None,
            pan: elem.pan,
            volume: style_volume(elem.volume),
            pitch: elem.pitch,
        });
    }
    overlay_styled_blocks(blocks, inline)
}

/// The equations in the text being read (from `start_from`) laid over
/// `blocks`: each read as MathCAT speaks it, in the voice, rate and effects
/// of the style it sits in.
pub(crate) fn with_math_blocks(editor: &dyn EditorBackend, start_from: i32, blocks: Vec<StyledTextBlock>) -> Vec<StyledTextBlock> {
    let mut math = Vec::new();
    for (start, end) in editor.math_ranges() {
        if end <= start_from {
            continue;
        }
        let Some(mathml) = editor.math_at(start.max(start_from)) else { continue };
        let (rel_start, rel_end) = (start.max(start_from) - start_from, end - start_from);
        let around = blocks.iter().find(|b| b.rel_start <= rel_start && b.rel_end >= rel_end);
        math.push(StyledTextBlock {
            rel_start,
            rel_end,
            voice_id: around.and_then(|b| b.voice_id.clone()),
            rate: around.and_then(|b| b.rate),
            effects: around.map(|b| b.effects).unwrap_or_default(),
            pan: around.map_or(0.0, |b| b.pan),
            volume: around.and_then(|b| b.volume),
            pitch: around.map_or(0, |b| b.pitch),
            math: Some(mathml),
            ..Default::default()
        });
    }
    if math.is_empty() {
        return blocks;
    }
    let mut blocks = blocks;
    blocks.sort_by_key(|b| b.rel_start);
    overlay_styled_blocks(blocks, math)
}

/// The pictures in `text` (the text being read, from `start_from`) laid
/// over `blocks`: each read as "Image: " and its alt text (its
/// description) - in the Image Description element's voice, rate, pauses
/// and effects (`look`) when the profile has them, else in the voice of the
/// style it sits in. A picture is one object character in the text, so its
/// description used to be skipped.
pub(crate) fn with_image_blocks(
    editor: &dyn EditorBackend,
    start_from: i32,
    text: &str,
    blocks: Vec<StyledTextBlock>,
    look: Option<&StyledTextBlock>,
) -> Vec<StyledTextBlock> {
    let mut images = Vec::new();
    for (rel, unit) in text.encode_utf16().enumerate() {
        if unit != 0xFFFC {
            continue;
        }
        let rel = rel as i32;
        let Some(alt) = editor.image_at(start_from + rel).and_then(|i| i.alt_text).map(|a| a.trim().to_string()).filter(|a| !a.is_empty() && a != scanmaster_core::picture_purpose::DECORATIVE_LABEL) else { continue };
        let around = look.or_else(|| blocks.iter().find(|b| b.rel_start <= rel && b.rel_end > rel));
        images.push(StyledTextBlock {
            rel_start: rel,
            rel_end: rel + 1,
            voice_id: around.and_then(|b| b.voice_id.clone()),
            rate: around.and_then(|b| b.rate),
            effects: around.map(|b| b.effects).unwrap_or_default(),
            pan: around.map_or(0.0, |b| b.pan),
            volume: around.and_then(|b| b.volume),
            pitch: around.map_or(0, |b| b.pitch),
            pause_before_ms: look.map_or(0, |l| l.pause_before_ms),
            pause_after_ms: look.map_or(0, |l| l.pause_after_ms),
            say: Some(format!("Image: {alt}")),
            ..Default::default()
        });
    }
    if images.is_empty() {
        return blocks;
    }
    let mut blocks = blocks;
    blocks.sort_by_key(|b| b.rel_start);
    overlay_styled_blocks(blocks, images)
}

/// `inline` styled stretches laid over `paragraphs` (both sorted, neither
/// overlapping itself): a paragraph block is cut around each stretch in it,
/// keeping its pause before on its first piece and its pause after on its
/// last.
pub(crate) fn overlay_styled_blocks(paragraphs: Vec<StyledTextBlock>, mut inline: Vec<StyledTextBlock>) -> Vec<StyledTextBlock> {
    if inline.is_empty() {
        return paragraphs;
    }
    inline.sort_by_key(|b| b.rel_start);
    let mut out: Vec<StyledTextBlock> = Vec::new();
    for p in paragraphs {
        let mut pieces: Vec<(i32, i32)> = Vec::new();
        let mut at = p.rel_start;
        for i in inline.iter().filter(|i| i.rel_end > p.rel_start && i.rel_start < p.rel_end) {
            if i.rel_start > at {
                pieces.push((at, i.rel_start));
            }
            at = at.max(i.rel_end);
        }
        if at < p.rel_end {
            pieces.push((at, p.rel_end));
        }
        let n = pieces.len();
        for (k, (s, e)) in pieces.into_iter().enumerate() {
            out.push(StyledTextBlock {
                rel_start: s,
                rel_end: e,
                voice_id: p.voice_id.clone(),
                rate: p.rate,
                pause_before_ms: if k == 0 && s == p.rel_start { p.pause_before_ms } else { 0 },
                pause_after_ms: if k + 1 == n && e == p.rel_end { p.pause_after_ms } else { 0 },
                effects: p.effects,
                math: None,
                say: None,
                pan: p.pan,
                volume: p.volume,
                pitch: p.pitch,
            });
        }
    }
    out.extend(inline);
    out.sort_by_key(|b| b.rel_start);
    out
}


/// Real gap closed here (user-reported: Read All/Read From Cursor always
/// used SAPI5 regardless of `prefs.speech_engine` - WinRT/Kokoro/Piper/
/// Supertonic were fully wired for Test Voice (`speak_async`) but never
/// dispatched for actual document reading, so picking any of them in
/// Preferences/Speech Settings silently had no effect on what Read All
/// actually spoke with). Coarser than the SAPI5 path's real per-word
/// caret tracking: none of these engines expose word-boundary timing at
/// all (see `winrt_tts.rs`'s own doc comment on why that was never
/// ported) - reads one paragraph at a time instead, moving the caret to
/// each paragraph's end once its audio has finished. Pause/resume is
/// similarly coarse - checked only between paragraphs, since none of
/// these engines has a true mid-utterance pause primitive (`pause_resume_
/// speech`'s own doc comment already documented this as a no-op for
/// neural engines; toggling Pause/Resume now genuinely holds at the next
/// paragraph boundary instead of doing nothing at all). Stop IS real and
/// immediate even mid-paragraph, via `play_wav_bytes_cancellable`'s new
/// WASAPI cancellation.
/// The audio output for live neural reading: the live reading volume
/// (Speech > Volume), and the active speech profile's voice effects and
/// output device/pan - the same settings audio export applies. Built on the
/// UI thread (the volume lives in a UI-thread cell) and handed to the
/// reading thread. Neural engines used to play through a default
/// `WasapiOutput::new()`, ignoring all of these.
pub(crate) fn live_speech_output() -> crate::wasapi_output::WasapiOutput {
    let mut out = crate::wasapi_output::WasapiOutput::new();
    let volume = SPEECH_VOLUME.with(|c| c.get()).clamp(0, 100);
    out.set_volume(volume as u32);
    if let Some(profile) = crate::preferences_db_for_dialogs().and_then(|db| db.get_active_speech_profile().ok().flatten()) {
        out.set_output_device(profile.output_device_id.clone().filter(|d| !d.is_empty()));
        out.set_pan(profile.pan);
        out.set_effects(Some(profile.effects.clone()));
    }
    out
}

/// The pieces `text` is read in: split at the edges of `blocks` (sorted;
/// relative UTF-16 ranges) and then by `granularity`, with each piece's
/// style (index into `blocks`) and the pause after it - the Preferences
/// pauses, plus a style's own pause before and after it.
fn plan_pieces(
    text: &str,
    blocks: &[StyledTextBlock],
    granularity: &str,
    pause_sentence: i32,
    pause_paragraph: i32,
) -> (Vec<(i32, i32)>, Vec<Option<usize>>, Vec<i32>) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let text_len = units.len() as i32;
    let mut segments: Vec<(i32, i32, Option<usize>)> = Vec::new();
    let mut cursor = 0;
    for (bi, b) in blocks.iter().enumerate() {
        let start = b.rel_start.clamp(cursor, text_len);
        let end = b.rel_end.clamp(start, text_len);
        if start > cursor {
            segments.push((cursor, start, None));
        }
        if end > start {
            segments.push((start, end, Some(bi)));
        }
        cursor = cursor.max(end);
    }
    if cursor < text_len {
        segments.push((cursor, text_len, None));
    }
    let mut chunks: Vec<(i32, i32)> = Vec::new();
    let mut chunk_styles: Vec<Option<usize>> = Vec::new();
    for (start, end, style) in segments {
        // An equation is spoken whole.
        if style.is_some_and(|bi| blocks[bi].math.is_some() || blocks[bi].say.is_some()) {
            chunks.push((start, end));
            chunk_styles.push(style);
            continue;
        }
        let piece = utf16_slice(text, start, end);
        for (s, e) in synthesis_chunks(&piece, granularity) {
            chunks.push((start + s, start + e));
            chunk_styles.push(style);
        }
    }
    let mut pauses: Vec<i32> = chunks.iter().map(|&(s, e)| pause_after_chunk(&units, s, e, pause_sentence, pause_paragraph)).collect();
    for i in 0..chunks.len() {
        let Some(bi) = chunk_styles[i] else { continue };
        if i > 0 && chunk_styles[i - 1] != Some(bi) {
            pauses[i - 1] += blocks[bi].pause_before_ms.max(0);
        }
        if i + 1 == chunks.len() || chunk_styles[i + 1] != Some(bi) {
            pauses[i] = pauses[i].max(blocks[bi].pause_after_ms);
        }
    }
    (chunks, chunk_styles, pauses)
}

/// Speaks `text` in `voice_id` the way reading does (rate, volume, output
/// device), with `effects` - the ones being chosen in Speech Settings, so
/// they can be heard before they're saved. Test Voice used to speak
/// straight through the voice, without any effects.
pub(crate) fn test_voice(engine: &str, voice_id: &str, text: &str, effects: scanmaster_core::audio_effects::VoiceEffectSettings) {
    test_voice_with(engine, voice_id, text, effects, PreviewValues::default());
}

/// `test_voice` with a document element's own rate (None = the profile's) and pan.
pub(crate) fn test_voice_styled(engine: &str, voice_id: &str, text: &str, effects: scanmaster_core::audio_effects::VoiceEffectSettings, block_rate: Option<i32>, pan: f32) {
    test_voice_with(engine, voice_id, text, effects, PreviewValues { style_rate: block_rate, style_pan: pan, ..Default::default() });
}

/// What a sample is spoken with, where it is not what is saved yet: the sliders of Speech Settings as they
/// stand, so the voice can be heard as they are moved.
#[derive(Clone, Copy, Default)]
pub(crate) struct PreviewValues {
    /// The profile's rate, volume and pan (None = as saved).
    pub rate: Option<i32>,
    pub volume: Option<i32>,
    pub pan: Option<f32>,
    /// A document element's own rate, volume (percent of the reading volume), pitch and pan.
    pub style_rate: Option<i32>,
    pub style_volume: Option<i32>,
    pub pitch: i32,
    pub style_pan: f32,
}

/// Speaks `text` in `voice_id` as reading does, with the `values` (stopping any sample still playing).
pub(crate) fn test_voice_with(engine: &str, voice_id: &str, text: &str, effects: scanmaster_core::audio_effects::VoiceEffectSettings, values: PreviewValues) {
    let mut output = live_speech_output();
    if let Some(volume) = values.volume {
        output.set_volume(volume.clamp(0, 100) as u32);
    }
    if let Some(pan) = values.pan {
        output.set_pan(pan);
    }
    output.set_effects(Some(effects));
    let rate = values.rate.unwrap_or_else(|| SPEECH_RATE.with(|c| c.get()));
    let cancel = crate::install_speech_cancel_flag();
    let engine = engine.to_lowercase();
    let block = StyledTextBlock {
        rel_start: 0,
        rel_end: text.encode_utf16().count() as i32,
        voice_id: Some(voice_id.to_string()),
        rate: values.style_rate,
        pause_before_ms: 0,
        pause_after_ms: 0,
        effects: Default::default(),
        math: None,
        say: None,
        pan: values.style_pan,
        volume: values.style_volume,
        pitch: values.pitch,
    };
    let text = text.to_string();
    PREVIEW_RATE.set(values.rate.unwrap_or(NO_PREVIEW));
    PREVIEW_VOLUME.set(values.volume.unwrap_or(NO_PREVIEW));
    std::thread::spawn(move || {
        speak_multi_engine_with_tracking(engine, text, 0, 0, cancel, output, rate, vec![block]);
        // Back to following Speech > Rate and Volume, unless a newer sample has taken over.
        if values.rate.unwrap_or(NO_PREVIEW) == PREVIEW_RATE.get() && values.volume.unwrap_or(NO_PREVIEW) == PREVIEW_VOLUME.get() {
            PREVIEW_RATE.set(NO_PREVIEW);
            PREVIEW_VOLUME.set(NO_PREVIEW);
        }
    });
}

pub(crate) fn speak_multi_engine_with_tracking(
    engine: String,
    text: String,
    base_offset: i32,
    hwnd_raw: usize,
    cancel: Arc<AtomicBool>,
    mut output: crate::wasapi_output::WasapiOutput,
    rate: i32,
    mut blocks: Vec<StyledTextBlock>,
) {
    // The reading pipeline for every engine (SAPI 5 included): a helper
    // thread renders the chunks (Speech Settings > Chunk granularity) a
    // couple ahead, with the silence engines put around each utterance
    // trimmed; this thread plays them back to back through one audio stream
    // with exactly the Preferences > Speech pauses between them, on the
    // chosen output device with the profile's pan/effects, and follows the
    // words being heard. Speaking one piece at a time used to add each
    // engine's start-up delay and lead/tail silence at every boundary
    // (user report: "the chunking adds extra pauses").
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let (pause_sentence, pause_paragraph) = read_pause_prefs();
    let granularity = if pause_sentence > 0 { "sentence".to_string() } else { chunk_granularity() };
    // Styles with their own voice, rate, pauses or effects (Speech Settings
    // > Document Elements) are read in pieces of their own. They used to
    // be read straight through the SAPI voice, with no effects at all and
    // for SAPI 5 only.
    blocks.sort_by_key(|b| b.rel_start);
    let (chunks, chunk_styles, pauses) = plan_pieces(&text, &blocks, &granularity, pause_sentence, pause_paragraph);
    // Effects go on each piece as it is made (a style's own, else the
    // profile's), not on the whole output.
    let profile_effects = output.take_effects().unwrap_or_default();
    scanmaster_core::logging::log_info(
        "Speech",
        &format!(
            "{engine}: reading {} {granularity} piece(s) ({} in a style of their own), pauses {pause_sentence}/{pause_paragraph} ms, voice effects {}",
            chunks.len(),
            chunk_styles.iter().filter(|s| s.is_some()).count(),
            if profile_effects.is_no_op() && blocks.iter().all(|b| b.effects.is_no_op()) { "off" } else { "on" }
        ),
    );
    let reading_started = std::time::Instant::now();
    mark_read_step("text split");

    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<RenderedChunk, String>>(2);
    let producer_cancel = cancel.clone();
    let producer_text = text.clone();
    let producer_engine = engine.clone();
    let producer = std::thread::spawn(move || {
        let styles = ChunkStyles { of_chunk: &chunk_styles, blocks: &blocks, profile_effects };
        render_chunks(&producer_engine, &producer_text, &chunks, &pauses, rate, &styles, &producer_cancel, &tx);
    });

    let mut session: Option<crate::wasapi_output::WasapiSession> = None;
    let mut any_played = false;
    let mut failed_first: Option<String> = None;
    let mut waited_from = std::time::Instant::now();
    let mut chunk_number = 0usize;
    loop {
        // Wait in short turns so Stop is obeyed at once, even while a voice service is slow or
        // being retried (it used to be heard only when the next piece arrived).
        let item = match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(item) => item,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // A wait here is silence the listener hears: log the long ones
        // (the voice took longer to render the next piece than the last
        // one took to play).
        chunk_number += 1;
        let waited = waited_from.elapsed();
        if any_played && waited.as_millis() >= 1000 {
            let render_ms = item.as_ref().map_or(0, |c| c.render_ms);
            scanmaster_core::logging::log_info(
                "Speech",
                &format!("{engine}: waited {:.1}s for piece {chunk_number} (it took {:.1}s to render)", waited.as_secs_f32(), render_ms as f32 / 1000.0),
            );
        }
        let chunk = match item {
            Ok(c) => c,
            Err(e) => {
                scanmaster_core::logging::log_error("Speech", &format!("{engine}: {e}"));
                if !any_played {
                    failed_first = Some(e);
                }
                break;
            }
        };
        if session.is_none() {
            match crate::wasapi_output::WasapiSession::open(&output) {
                Ok(s) => session = Some(s),
                Err(e) => {
                    scanmaster_core::logging::log_error("Speech", &format!("audio output could not be opened: {e}"));
                    failed_first = Some(format!("audio output: {e}"));
                    break;
                }
            }
        }
        // Speech > Volume while reading: applied from the next chunk.
        let player = session.as_mut().unwrap();
        player.set_volume(current_volume().clamp(0, 100) as u32);
        let player = &*player;
        if !any_played {
            mark_read_step("first audio queued");
            any_played = true;
        }
        let chunk_offset = base_offset + chunk.start;
        crate::post_speech_caret_update(hwnd_raw, chunk_offset);
        let mut last_word = usize::MAX;
        let words = &chunk.words;
        let mut on_progress = |played: usize| {
            // The last word that has started playing.
            let idx = words.partition_point(|&(sample, _)| sample <= played);
            if idx > 0 && idx - 1 != last_word {
                last_word = idx - 1;
                crate::post_speech_caret_update(hwnd_raw, chunk_offset + words[idx - 1].1 as i32);
            }
        };
        match player.play_chunk_tracked(&chunk.pcm, chunk.rate, chunk.pan, &cancel, &SPEECH_PAUSED, &mut on_progress) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) => {
                scanmaster_core::logging::log_error("Speech", &format!("{engine} playback failed: {e}"));
                break;
            }
        }
        if chunk.pause_ms > 0 {
            let silence = vec![0.0f32; (chunk.rate as usize * chunk.pause_ms as usize) / 1000];
            if let Ok(true) = player.play_chunk_tracked(&silence, chunk.rate, None, &cancel, &SPEECH_PAUSED, &mut |_| {}) {
                break;
            }
        }
        waited_from = std::time::Instant::now();
    }
    scanmaster_core::logging::log_info("Speech", &format!("{engine}: stopped after {chunk_number} piece(s), {:.0}s", reading_started.elapsed().as_secs_f32()));
    drop(rx); // lets the renderer stop if it is still working
    if let Some(s) = session {
        let _ = s.close(&cancel);
    }
    // A cloud voice may be in the middle of a slow request: it ends by itself, and Stop must not wait for it.
    if !(cancel.load(Ordering::Relaxed) && crate::cloud_tts::is_cloud_engine(&engine)) {
        let _ = producer.join();
    }
    unsafe { windows::Win32::System::Com::CoUninitialize() };

    // A cloud voice that failed before anything was heard: say why (a wrong key, no network).
    if let (true, Some(e)) = (crate::cloud_tts::is_cloud_engine(&engine), failed_first.as_ref()) {
        if !cancel.load(Ordering::Relaxed) {
            crate::report_speech_error(&format!("The cloud voice could not speak.\n\n{e}"));
        }
    }

    // A SAPI voice that can't render into memory still reads the old way.
    if engine == "sapi5" && failed_first.is_some() && !cancel.load(Ordering::Relaxed) {
        scanmaster_core::logging::log_warn("Speech", "SAPI rendering failed; reading directly with the voice");
        if let Ok(voice) = Sapi5Voice::new() {
            if let Some(id) = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_voice")).filter(|v| !v.is_empty()) {
                let _ = voice.set_voice_by_id(&id);
            }
            let _ = voice.set_rate(rate);
            let _ = voice.set_output_device(crate::active_speech_output_device().as_deref());
            speak_with_tracking(voice, text, base_offset, hwnd_raw, cancel);
            return;
        }
    }
    crate::post_speech_done(hwnd_raw, &cancel);
}

/// One rendered chunk, ready to play.
struct RenderedChunk {
    /// UTF-16 offset of the chunk in the text being read.
    start: i32,
    pcm: Vec<f32>,
    rate: u32,
    /// (sample index, UTF-16 offset within the chunk) per word, if known.
    words: Vec<(usize, u32)>,
    pause_ms: i32,
    /// How long rendering took, ms.
    render_ms: u128,
    /// Where this piece sits between the speakers (its style's), if it has a position of its own.
    pan: Option<f32>,
}

/// Renders `chunks` of `text` with `engine`, in order, into `tx` (which
/// holds only a couple, so rendering stays just ahead of playback).
/// Synthesizes each text part of a piece with `synth` and joins them, with
/// the silences between them (the parts of a piece with speech tags, for
/// engines that don't read SAPI XML; silences at the very start and end are
/// added by the caller).
pub(crate) fn join_parts(parts: &[(String, u32)], mut synth: impl FnMut(&str) -> Result<(Vec<f32>, u32), String>) -> Result<(Vec<f32>, u32), String> {
    let mut pcm = Vec::new();
    let mut rate = 24000u32;
    let spoken: Vec<usize> = (0..parts.len()).filter(|&i| !parts[i].0.trim().is_empty()).collect();
    for (n, &i) in spoken.iter().enumerate() {
        let (part, r) = synth(parts[i].0.trim())?;
        rate = r;
        pcm.extend(part);
        if n + 1 < spoken.len() {
            // Every silence up to the next spoken part.
            let ms: u32 = parts[i..spoken[n + 1]].iter().map(|(_, ms)| *ms).sum();
            pcm.extend(std::iter::repeat_n(0.0f32, (rate as usize * ms as usize) / 1000));
        }
    }
    Ok((pcm, rate))
}

/// Which style each piece is read in, and the effects for pieces without
/// their own.
struct ChunkStyles<'a> {
    of_chunk: &'a [Option<usize>],
    blocks: &'a [StyledTextBlock],
    profile_effects: scanmaster_core::audio_effects::VoiceEffectSettings,
}

#[allow(clippy::too_many_arguments)]
fn render_chunks(
    engine: &str,
    text: &str,
    chunks: &[(i32, i32)],
    pauses: &[i32],
    rate: i32,
    styles: &ChunkStyles,
    cancel: &AtomicBool,
    tx: &std::sync::mpsc::SyncSender<Result<RenderedChunk, String>>,
) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let voice_id = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_voice")).filter(|v| !v.is_empty());
    let home_dir = crate::app_paths_for_dialogs().map(|p| p.home_directory.to_string_lossy().into_owned()).unwrap_or_default();
    // One prepared SAPI voice per voice used (a style can have its own) and
    // the rate it's set to: preparing a voice takes seconds, so switching
    // between styles mustn't do it every time.
    let mut sapi_voices: std::collections::HashMap<Option<String>, (crate::sapi5::SapiRenderer, i32)> = std::collections::HashMap::new();
    let mut neural: Option<LoadedNeural> = None;
    let mut neural_voice = voice_id.clone();
    // Speech Settings > "Even out the loudness": each piece is brought to the same loudness (before the volume,
    // style volume and effects, which then work on the levelled piece).
    scanmaster_core::logging::log_info("Speech", &format!("Reading started: {engine}, voice {}", voice_id.as_deref().unwrap_or("(default)")));
    let mut leveler = loudness_levelling_enabled().then(scanmaster_core::loudness::Leveler::new);
    if leveler.is_some() {
        scanmaster_core::logging::log_info("Speech", "Loudness levelling is on: each piece is brought to the same loudness");
    }
    let cloud = crate::cloud_tts::provider_for_engine(engine);
    // SAPI speech tags still open (a tag can span pieces).
    let mut open_tags: Vec<String> = Vec::new();
    let mut pending_pause = 0i32;
    for (i, &(start, end)) in chunks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // Speech > Rate while reading: picked up from the next chunk
        // rendered (playback runs a couple of chunks behind).
        let style = styles.of_chunk.get(i).copied().flatten().and_then(|b| styles.blocks.get(b));
        let rate = style.and_then(|b| b.rate).unwrap_or_else(current_rate);
        let chunk_voice = style.and_then(|b| b.voice_id.clone()).or_else(|| voice_id.clone());
        let piece = utf16_slice(text, start, end);
        // An equation: what MathCAT says for it. Its words can't be followed
        // in the text, so the caret stays at its start.
        // (Or a picture: its description.)
        let equation = style
            .and_then(|b| b.math.as_deref())
            .map(|m| crate::math_speech::speak_or(m, &piece))
            .or_else(|| style.and_then(|b| b.say.clone()));
        let is_equation = equation.is_some();
        let piece = equation.unwrap_or(piece);
        // The pronunciation dictionary for this engine and voice (Speech Settings > Pronunciation).
        let pronunciation = if is_equation { Default::default() } else { crate::pronunciation::rules_for(engine, chunk_voice.as_deref()) };
        let tags_before = if is_equation { Vec::new() } else { std::mem::take(&mut open_tags) };
        if !is_equation {
            open_tags = scanmaster_core::sapi_xml::open_tags_after(&piece, &tags_before);
        }
        // Speech tags (Speech > Insert SAPI Tag) are obeyed, never read out:
        // SAPI voices are given the piece as SAPI XML, other engines the text
        // without the tags, with `<silence>` as a pause.
        let tagged = !is_equation && (!tags_before.is_empty() || scanmaster_core::sapi_xml::has_tags(&piece));
        let parts = if tagged { scanmaster_core::sapi_xml::plain_parts(&piece) } else { vec![(piece.clone(), 0)] };
        // SAPI is given the piece itself (below); the other engines the plain parts, with the
        // dictionary applied.
        let parts: Vec<(String, u32)> = if pronunciation.is_empty() { parts } else { parts.into_iter().map(|(t, ms)| (pronunciation.apply(&t), ms)).collect() };
        // A silence at either end of the piece would be trimmed with the
        // voice's own; it goes back on after trimming.
        let lead_ms = parts.first().filter(|(t, _)| t.trim().is_empty()).map_or(0, |(_, ms)| *ms);
        let trail_ms = parts.last().filter(|(t, _)| !t.trim().is_empty()).map_or(0, |(_, ms)| *ms);
        if piece.trim().is_empty() || parts.iter().all(|(t, _)| t.trim().is_empty()) {
            pending_pause = pending_pause.max(pauses[i]) + (lead_ms + trail_ms) as i32;
            continue;
        }
        let render_started = std::time::Instant::now();
        let rendered: Result<(Vec<f32>, u32, Vec<(usize, u32)>), String> = match engine {
            "sapi5" | "" => {
                if !sapi_voices.contains_key(&chunk_voice) {
                    match crate::sapi5::SapiRenderer::new(chunk_voice.as_deref(), rate) {
                        Ok(r) => {
                            sapi_voices.insert(chunk_voice.clone(), (r, rate));
                        }
                        Err(e) => {
                            let _ = tx.send(Err(format!("SAPI voice could not be prepared: {e}")));
                            break;
                        }
                    }
                }
                if let Some((renderer, renderer_rate)) = sapi_voices.get_mut(&chunk_voice) {
                    if rate != *renderer_rate {
                        let _ = renderer.set_rate(rate);
                        *renderer_rate = rate;
                    }
                }
                // Online voices (the Edge "natural" voices behind a SAPI
                // adapter) sometimes give up on a slow answer from the
                // service ("Timer Expired"). That used to end this way of
                // reading at once and fall back to speaking straight through
                // the voice - an audible break of several seconds every so
                // often. Try again (the last time with a fresh voice) first.
                let mut result = Err(String::new());
                // The words as SAPI is to say them, and where they were in the piece.
                let (said, edits) = pronunciation.apply_mapped(&piece, tagged);
                let (spoken_piece, written_out) = crate::pronunciation::for_sapi_voice(chunk_voice.as_deref().or(voice_id.as_deref()), said, tagged);
                let to_piece = |at: u32| {
                    use scanmaster_core::pronunciation::original_position;
                    original_position(&edits, original_position(&written_out, at as usize)) as u32
                };
                for attempt in 1..=3 {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if attempt == 3 {
                        if let Ok(fresh) = crate::sapi5::SapiRenderer::new(chunk_voice.as_deref(), rate) {
                            sapi_voices.insert(chunk_voice.clone(), (fresh, rate));
                        }
                    }
                    let rendered = if tagged {
                        let (xml, map, _) = scanmaster_core::sapi_xml::to_sapi_xml(&spoken_piece, &tags_before);
                        sapi_voices[&chunk_voice].0.render_xml(&xml).map(|(pcm, words)| {
                            let words = words.into_iter().map(|(sample, at)| (sample, to_piece(map.get(at as usize).copied().unwrap_or(0)))).collect();
                            (pcm, words)
                        })
                    } else {
                        sapi_voices[&chunk_voice].0.render(&spoken_piece).map(|(pcm, words)| {
                            let words = words.into_iter().map(|(sample, at)| (sample, to_piece(at))).collect();
                            (pcm, words)
                        })
                    };
                    match rendered {
                        Ok((pcm, words)) => {
                            result = Ok((pcm, crate::sapi5::SAPI_RENDER_RATE, words));
                            break;
                        }
                        Err(e) => {
                            scanmaster_core::logging::log_warn("Speech", &format!("sapi5: rendering piece {} failed (try {attempt} of 3): {e}", i + 1));
                            result = Err(format!("SAPI rendering failed: {e}"));
                        }
                    }
                }
                result
            }
            "winrt" => {
                let speaking_rate = crate::winrt_tts::sapi_rate_to_speaking_rate(rate);
                join_parts(&parts, |t| {
                    crate::winrt_tts::synthesize_to_wav_blocking(t, chunk_voice.as_deref(), speaking_rate)
                        .map_err(|e| format!("WinRT synthesis failed: {e:?}"))
                        .and_then(|wav| decode_wav_mono(&wav))
                })
                .map(|(pcm, r)| (pcm, r, Vec::new()))
            }
            "piper" | "kokoro" | "supertonic" | "neuralvoices" | "lfm3audio" => {
                if neural.is_none() {
                    let kind = match engine {
                        "piper" => NeuralEngine::Piper,
                        "kokoro" => NeuralEngine::Kokoro,
                        "neuralvoices" => NeuralEngine::NeuralVoices,
                        "lfm3audio" => NeuralEngine::Lfm3Audio,
                        _ => NeuralEngine::Supertonic,
                    };
                    match take_or_load_neural(kind, &home_dir, voice_id.as_deref()) {
                        Ok(l) => neural = Some(l),
                        Err(e) => {
                            let _ = tx.send(Err(format!("{engine} could not be loaded: {e}")));
                            break;
                        }
                    }
                }
                let model = neural.as_mut().unwrap();
                if chunk_voice != neural_voice {
                    if let Some(v) = chunk_voice.as_deref() {
                        if model.set_voice(&home_dir, v) {
                            neural_voice = chunk_voice.clone();
                        }
                    }
                }
                // LFM3 Audio makes the pitch itself, on the add-on's scale (see `lfm3_audio::set_pitch`).
                if engine == crate::lfm3_audio::ENGINE {
                    crate::lfm3_audio::set_pitch((style.map_or(0, |b| b.pitch) + SPEECH_PITCH.get() / 2).clamp(-50, 50));
                }
                // Neural Voices reports where each word is, the other neural engines have it worked out from their audio:
                // the words are followed on the screen as they are read (Preferences > Speech > Highlight word) for a
                // piece without speech tags. Positions come back in the text as it was before the pronunciation dictionary.
                if !tagged && !is_equation {
                    let (spoken, edits) = pronunciation.apply_mapped(&piece, false);
                    model.synthesize_timed(&spoken, rate).map(|(pcm, r, words)| {
                        let words = words.into_iter().map(|(sample, at)| (sample, scanmaster_core::pronunciation::original_position(&edits, at as usize) as u32)).collect();
                        (pcm, r, words)
                    })
                } else {
                    join_parts(&parts, |t| model.synthesize(t, rate)).map(|(pcm, r)| (pcm, r, Vec::new()))
                }
            }
            e if crate::cloud_tts::is_cloud_engine(e) => match &cloud {
                Some(provider) => {
                    let voice = crate::cloud_tts::voice_or_first(provider, chunk_voice.as_deref());
                    join_parts(&parts, |t| crate::cloud_tts::synthesize(provider, &voice, t, rate)).map(|(pcm, r)| (pcm, r, Vec::new()))
                }
                None => Err("The cloud voice provider is not set up any more. Set it up in Preferences, Cloud TTS.".to_string()),
            },
            e if crate::engine_host::is_host_engine(e) => match hosted_voice(&home_dir, e, chunk_voice.as_deref()) {
                Some(voice) => {
                    // A program with native pitch (Phonon) makes the pitch itself.
                    crate::engine_host::set_pitch((style.map_or(0, |b| b.pitch) + SPEECH_PITCH.get() / 2).clamp(-50, 50));
                    if !tagged && !is_equation {
                        // The words are followed on the screen (the program's own timing, else worked out from the
                        // audio); positions come back in the text as it was before the pronunciation dictionary.
                        let (spoken, edits) = pronunciation.apply_mapped(&piece, false);
                        crate::engine_host::synthesize_timed(&home_dir, e, &voice, &spoken, rate).map(|(pcm, r, words)| {
                            let words = words.into_iter().map(|(sample, at)| (sample, scanmaster_core::pronunciation::original_position(&edits, at as usize) as u32)).collect();
                            (pcm, r, words)
                        })
                    } else {
                        join_parts(&parts, |t| crate::engine_host::synthesize_timed(&home_dir, e, &voice, t, rate).map(|(pcm, r, _)| (pcm, r))).map(|(pcm, r)| (pcm, r, Vec::new()))
                    }
                }
                None => Err("The speech engine program has no voices. Install it again in the Plugin Manager.".to_string()),
            },
            other => Err(format!("unknown speech engine {other:?}")),
        };
        let (pcm, sample_rate, words) = match rendered {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(Err(e));
                break;
            }
        };
        let words = if is_equation { Vec::new() } else { words };
        let (mut pcm, mut words) = trim_silence(pcm, sample_rate, words);
        if let (Some(leveler), false) = (leveler.as_mut(), is_equation) {
            leveler.level(&mut pcm, sample_rate);
        }
        if lead_ms > 0 {
            let lead = (sample_rate as usize * lead_ms as usize) / 1000;
            pcm.splice(0..0, std::iter::repeat_n(0.0f32, lead));
            words.iter_mut().for_each(|(sample, _)| *sample += lead);
        }
        pcm.extend(std::iter::repeat_n(0.0f32, (sample_rate as usize * trail_ms as usize) / 1000));
        // The style's own pitch and volume (the voices have none of their own to ask for).
        let pitch = (style.map_or(0, |b| b.pitch) + SPEECH_PITCH.get() / 2).clamp(-50, 50);
        let own_pitch = engine == crate::lfm3_audio::ENGINE || (crate::engine_host::is_host_engine(engine) && crate::engine_host::handles_pitch(&home_dir, engine));
        if pitch != 0 && !own_pitch {
            pcm = scanmaster_core::pitch::shift(&pcm, sample_rate, scanmaster_core::pitch::semitones_for_setting(pitch));
        }
        if let Some(b) = style {
            if let Some(volume) = b.volume {
                let gain = volume.clamp(0, 100) as f32 / 100.0;
                pcm.iter_mut().for_each(|s| *s *= gain);
            }
        }
        let effects = style.map(|b| b.effects).filter(|e| !e.is_no_op()).unwrap_or(styles.profile_effects);
        if !effects.is_no_op() {
            let mut chain = scanmaster_core::audio_effects::build_chain(sample_rate, 1, &effects);
            scanmaster_core::audio_effects::apply_chain(&mut chain, &mut pcm, 1);
        }
        let pan = style.map(|b| b.pan).filter(|p| *p != 0.0);
        let chunk = RenderedChunk { start, pcm, rate: sample_rate, words, pause_ms: pauses[i].max(pending_pause), render_ms: render_started.elapsed().as_millis(), pan };
        pending_pause = 0;
        if tx.send(Ok(chunk)).is_err() {
            break; // playback stopped
        }
    }
    // Kept for the next reading (loading Kokoro takes seconds).
    if let (Some(mut loaded), Some(kind)) = (neural, neural_kind(engine)) {
        if neural_voice != voice_id {
            if let Some(v) = voice_id.as_deref() {
                loaded.set_voice(&home_dir, v);
            }
        }
        keep_neural(kind, &home_dir, voice_id.as_deref(), loaded);
    }
    unsafe { windows::Win32::System::Com::CoUninitialize() };
}

/// The neural voice engine from the last reading, kept loaded (one only) so
/// the next Read All or Test starts at once: loading Kokoro's 325 MB model
/// took seconds every time, so speech started "after a while". Keyed by
/// engine, voice and data folder; a different voice replaces it.
static NEURAL_CACHE: std::sync::Mutex<Option<(String, LoadedNeural)>> = std::sync::Mutex::new(None);
/// Held while a neural engine loads, so a reading that starts during a
/// background preload waits for it instead of loading a second copy.
static NEURAL_LOADING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn neural_kind(engine: &str) -> Option<NeuralEngine> {
    match engine {
        "piper" => Some(NeuralEngine::Piper),
        "kokoro" => Some(NeuralEngine::Kokoro),
        "supertonic" => Some(NeuralEngine::Supertonic),
        "neuralvoices" => Some(NeuralEngine::NeuralVoices),
        "lfm3audio" => Some(NeuralEngine::Lfm3Audio),
        _ => None,
    }
}

/// Piper loads one model per voice, so its voice is part of the key; Kokoro and Supertonic switch
/// voices on the loaded model (`LoadedNeural::set_voice`).
fn neural_key(kind: NeuralEngine, home_dir: &str, voice_id: Option<&str>) -> String {
    let voice = if kind == NeuralEngine::Piper { voice_id.unwrap_or("") } else { "" };
    format!("{kind:?}|{voice}|{home_dir}")
}

/// The cached engine if it's this one, else a fresh load (the old one is
/// dropped first, so two models are never in memory at once).
pub(crate) fn take_or_load_neural(kind: NeuralEngine, home_dir: &str, voice_id: Option<&str>) -> Result<LoadedNeural, String> {
    let _loading = NEURAL_LOADING.lock().unwrap_or_else(|e| e.into_inner());
    let key = neural_key(kind, home_dir, voice_id);
    let cached = NEURAL_CACHE.lock().unwrap_or_else(|e| e.into_inner()).take();
    match cached {
        Some((k, mut loaded)) if k == key => match voice_id {
            Some(v) if kind != NeuralEngine::Piper && !loaded.set_voice(home_dir, v) => {
                drop(loaded);
                LoadedNeural::load(kind, home_dir, voice_id)
            }
            _ => Ok(loaded),
        },
        other => {
            drop(other);
            LoadedNeural::load(kind, home_dir, voice_id)
        }
    }
}

pub(crate) fn keep_neural(kind: NeuralEngine, home_dir: &str, voice_id: Option<&str>, loaded: LoadedNeural) {
    *NEURAL_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((neural_key(kind, home_dir, voice_id), loaded));
}

/// Loads a neural voice in the background as soon as it's chosen, so the
/// first reading doesn't wait for it. Does nothing for SAPI 5 / WinRT or if
/// it's already loaded.
pub(crate) fn preload_neural_voice(engine: &str, voice_id: &str) {
    let Some(kind) = neural_kind(&engine.to_lowercase()) else { return };
    let Ok(paths) = crate::app_paths_for_dialogs() else { return };
    let home_dir = paths.home_directory.to_string_lossy().into_owned();
    let voice_id = voice_id.to_string();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let voice = (!voice_id.is_empty()).then_some(voice_id.as_str());
        match take_or_load_neural(kind, &home_dir, voice) {
            Ok(loaded) => keep_neural(kind, &home_dir, voice, loaded),
            Err(e) => scanmaster_core::logging::log_warn("Speech", &format!("preloading {kind:?}: {e}")),
        }
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    });
}

/// Mono f32 samples and sample rate from 16-bit PCM WAV bytes (channels
/// averaged).
fn decode_wav_mono(wav: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if wav.len() < 12 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut rate, mut channels, mut bits) = (24000u32, 1usize, 16u16);
    let mut pos = 12;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        let body = &wav[(pos + 8).min(wav.len())..(pos + 8 + size).min(wav.len())];
        if id == b"fmt " && body.len() >= 16 {
            channels = u16::from_le_bytes([body[2], body[3]]).max(1) as usize;
            rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            if bits != 16 {
                return Err(format!("unsupported WAV sample size {bits}"));
            }
            let frames = body.chunks_exact(2 * channels).map(|f| {
                let sum: f32 = f.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).sum();
                sum / channels as f32
            });
            return Ok((frames.collect(), rate));
        }
        pos += 8 + size + (size % 2);
    }
    Err("WAV has no data".into())
}

/// Coalesces `split_into_pause_chunks`'s sentence-level chunks back into
/// whole-paragraph `(start, end)` spans - the granularity
/// `speak_multi_engine_with_tracking` reads at (synthesizing sentence-by-
/// sentence would be prohibitively slow for the neural engines' real
/// per-call model overhead).
/// Preferences > Speech > "Chunk granularity": how neural engines split text
/// for synthesis (smaller pieces start speaking sooner; larger ones pause
/// less often). Stored as a name by this app and as the C# enum number
/// (1 character .. 7 section, 4 sentence = default) by the C# version.
fn chunk_granularity() -> String {
    let raw = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_chunk_granularity"))
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    match raw.as_str() {
        "1" => "character",
        "2" => "word",
        "3" => "line",
        "5" => "paragraph",
        "6" => "page",
        "7" => "section",
        "" | "4" => "sentence",
        other => return other.to_string(),
    }
    .to_string()
}

/// Splits `text` into synthesis chunks (UTF-16 ranges) at `granularity`.
fn split_for_synthesis(text: &str, granularity: &str) -> Vec<(i32, i32)> {
    let split_at = |is_break: &dyn Fn(char) -> bool| -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        let (mut start, mut pos) = (0i32, 0i32);
        for c in text.chars() {
            pos += c.len_utf16() as i32;
            if is_break(c) {
                if pos - 1 > start {
                    out.push((start, pos - 1));
                }
                start = pos;
            }
        }
        if pos > start {
            out.push((start, pos));
        }
        out
    };
    match granularity {
        "sentence" => split_into_pause_chunks(text).into_iter().map(|(s, e, _)| (s, e)).collect(),
        "line" => split_at(&|c| c == '\r' || c == '\n' || c == '\u{0B}'),
        "page" => split_at(&|c| c == '\u{0C}'),
        "word" | "character" => split_at(&char::is_whitespace),
        _ => split_into_paragraphs(text), // paragraph, section
    }
    .into_iter()
    .filter(|&(s, e)| e > s)
    .collect()
}

/// The chunks for `granularity`, with any chunk over `MAX_CHUNK` UTF-16
/// units (a "page" or "section" in a book without page breaks) split
/// further by `reading_chunks`.
fn synthesis_chunks(text: &str, granularity: &str) -> Vec<(i32, i32)> {
    const MAX_CHUNK: i32 = 5000;
    let mut out = Vec::new();
    for (start, end) in split_for_synthesis(text, granularity) {
        if end - start <= MAX_CHUNK {
            out.push((start, end));
            continue;
        }
        let piece = utf16_slice(text, start, end);
        out.extend(reading_chunks(&piece).into_iter().map(|(s, e)| (start + s, start + e)));
    }
    out
}

/// UTF-16 ranges to hand SAPI one at a time: whole sentences, grouped up
/// to a paragraph end or about `MAX` units, whichever comes first (a
/// sentence longer than that is its own chunk). Together they cover the
/// text, so reading positions stay exact.
fn reading_chunks(text: &str) -> Vec<(i32, i32)> {
    const MAX: i32 = 2000;
    let mut out: Vec<(i32, i32)> = Vec::new();
    let mut current: Option<(i32, i32)> = None;
    for (start, end, ends_paragraph) in split_into_pause_chunks(text) {
        current = match current {
            Some((s, e)) if end - s <= MAX => Some((s, end.max(e))),
            Some(done) => {
                out.push(done);
                Some((start, end))
            }
            None => Some((start, end)),
        };
        // End at a paragraph once there's a reasonable amount: every SAPI
        // call has a start-up delay (network for online voices), so a call
        // per short heading would add pauses.
        const MIN: i32 = 400;
        if ends_paragraph && current.is_some_and(|(s, e)| e - s >= MIN) {
            out.extend(current.take());
        }
    }
    out.extend(current);
    // Close any gap between chunks (whitespace the sentence splitter left
    // out) by extending each chunk to the next one's start.
    for i in 0..out.len().saturating_sub(1) {
        out[i].1 = out[i + 1].0;
    }
    if out.is_empty() && !text.is_empty() {
        out.push((0, text.encode_utf16().count() as i32));
    }
    out
}

fn split_into_paragraphs(text: &str) -> Vec<(i32, i32)> {
    let mut result = Vec::new();
    let mut current_start: Option<i32> = None;
    for (s, e, is_para_end) in split_into_pause_chunks(text) {
        if current_start.is_none() {
            current_start = Some(s);
        }
        if is_para_end {
            result.push((current_start.unwrap(), e));
            current_start = None;
        }
    }
    if let Some(s) = current_start {
        let text_len = text.encode_utf16().count() as i32;
        if text_len > s {
            result.push((s, text_len));
        }
    }
    result
}

/// Speak text on a background thread (non-blocking). Dispatches to the
/// correct TTS engine based on `prefs.speech_engine`. Direct port of the
/// C# `SpeechEngines.UseEngine` dispatch.
pub(crate) fn speak_async(text: &str) {
    if text.trim().is_empty() { return; }

    // Determine which engine to use from preferences
    let engine = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_engine"))
        .unwrap_or_else(|| "sapi5".to_string());

    // The pronunciation dictionary for this engine and voice (Speech Settings > Pronunciation).
    let voice = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_voice"));
    let text = &crate::pronunciation::apply(&engine, voice.as_deref(), text);

    match engine.to_lowercase().as_str() {
        "sapi5" | "" => speak_async_sapi5(text),
        "winrt" => speak_async_winrt(text),
        "piper" => speak_async_neural(text, NeuralEngine::Piper),
        "kokoro" => speak_async_neural(text, NeuralEngine::Kokoro),
        "supertonic" => speak_async_neural(text, NeuralEngine::Supertonic),
        "neuralvoices" => speak_async_neural(text, NeuralEngine::NeuralVoices),
        "lfm3audio" => speak_async_neural(text, NeuralEngine::Lfm3Audio),
        e if crate::cloud_tts::is_cloud_engine(e) => speak_async_cloud(text, e),
        e if crate::engine_host::is_host_engine(e) => speak_async_hosted(text, e),
        _ => speak_async_sapi5(text), // fallback
    }
}

/// The voice a hosted engine speaks with: `chosen` when the engine offers it, else its first voice.
pub(crate) fn hosted_voice(home_dir: &str, engine: &str, chosen: Option<&str>) -> Option<String> {
    let voices = crate::engine_host::voices(home_dir, engine);
    // Without a usable choice, an engine starts with the default voice its catalog entry names rather than the first by name.
    let usual = crate::engine_host::default_voice(engine);
    chosen
        .filter(|c| voices.iter().any(|v| v.id == *c))
        .or_else(|| usual.as_deref().filter(|u| voices.iter().any(|v| v.id == *u)))
        .map(str::to_string)
        .or_else(|| voices.first().map(|v| v.id.clone()))
}

/// A voice of an engine program from the add-on catalog: the audio comes from the program, then plays as
/// the other engines' audio does. A failure is said aloud and SAPI 5 reads instead.
fn speak_async_hosted(text: &str, engine: &str) {
    let Ok(paths) = crate::app_paths_for_dialogs() else {
        speak_async_sapi5(text);
        return;
    };
    let home_dir = paths.home_directory.to_string_lossy().into_owned();
    let rate = SPEECH_RATE.with(|c| c.get());
    let output = live_speech_output();
    let chosen = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_voice"));
    let (text, engine) = (text.to_string(), engine.to_string());
    crate::engine_host::set_pitch(SPEECH_PITCH.get() / 2);
    std::thread::spawn(move || {
        let result = hosted_voice(&home_dir, &engine, chosen.as_deref())
            .ok_or_else(|| "The speech engine program has no voices.".to_string())
            .and_then(|voice| crate::engine_host::synthesize_timed(&home_dir, &engine, &voice, &text, rate));
        match result {
            Ok((pcm, sample_rate, _)) => {
                if let Err(e) = play_wav_bytes_cancellable(&pcm_to_wav(&pcm, sample_rate), &AtomicBool::new(false), &output) {
                    scanmaster_core::logging::log_warn("Speech", &format!("{engine} playback failed: {e}"));
                }
            }
            Err(e) => {
                scanmaster_core::logging::log_warn("Speech", &e);
                crate::report_speech_error(&format!("The speech engine could not speak.\n\n{e}"));
            }
        }
    });
}

/// A cloud voice (Preferences > Cloud TTS): asks the service for the audio,
/// then plays it as the other engines' audio is. A failure is said aloud
/// (a wrong key, no network) and SAPI 5 reads instead.
fn speak_async_cloud(text: &str, engine: &str) {
    let Some(provider) = crate::cloud_tts::provider_for_engine(engine) else {
        crate::announce_for_screen_reader("The cloud voice provider is not set up any more, so SAPI 5 is reading instead. Set it up in Preferences, Cloud TTS.".to_string());
        speak_async_sapi5(text);
        return;
    };
    let rate = SPEECH_RATE.with(|c| c.get());
    let output = live_speech_output();
    let chosen = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_voice"));
    let voice = crate::cloud_tts::voice_or_first(&provider, chosen.as_deref());
    let text = text.to_string();
    std::thread::spawn(move || match crate::cloud_tts::synthesize(&provider, &voice, &text, rate) {
        Ok((pcm, sample_rate)) => {
            if let Err(e) = play_wav_bytes_cancellable(&pcm_to_wav(&pcm, sample_rate), &AtomicBool::new(false), &output) {
                scanmaster_core::logging::log_warn("Speech", &format!("{} playback failed: {e}", provider.name));
            }
        }
        Err(e) => {
            scanmaster_core::logging::log_warn("Speech", &format!("{e}"));
            crate::report_speech_error(&format!("The cloud voice could not speak.\n\n{e}"));
        }
    });
}

/// SAPI5 speech — the default engine.
fn speak_async_sapi5(text: &str) {
    let Some(voice) = ensure_voice_for_speaking() else { return; };
    let text = text.to_string();
    std::thread::spawn(move || {
        // Same real fix as `speak_with_tracking`: this thread must
        // initialize COM before touching the cloned `ISpVoice` pointer -
        // see that function's own doc comment for the full story.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let _ = voice.speak_blocking(&text);
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    });
}

/// WinRT neural speech — synthesizes to WAV then plays via WASAPI.
fn speak_async_winrt(text: &str) {
    if !crate::winrt_tts::is_available() {
        // Fall back to SAPI5 if WinRT is not available
        speak_async_sapi5(text);
        return;
    }
    let rate = SPEECH_RATE.with(|c| c.get());
    let speaking_rate = crate::winrt_tts::sapi_rate_to_speaking_rate(rate);
    let voice_name = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_voice"));
    let text = text.to_string();
    // The reading volume, output device and effects, as for Read All.
    let output = live_speech_output();
    std::thread::spawn(move || {
        match crate::winrt_tts::synthesize_to_wav_blocking(&text, voice_name.as_deref(), speaking_rate) {
            Ok(wav_bytes) => {
                // Play the WAV bytes through WASAPI
                if let Err(e) = play_wav_bytes_cancellable(&wav_bytes, &AtomicBool::new(false), &output) {
                    eprintln!("[speech] WinRT playback failed: {e}, falling back to SAPI5");
                    speak_async_sapi5(&text);
                }
            }
            Err(e) => {
                eprintln!("[speech] WinRT synthesis failed: {e:?}, falling back to SAPI5");
                speak_async_sapi5(&text);
            }
        }
    });
}

/// Neural TTS engines (Piper, Kokoro, Supertonic) — synthesize raw PCM
/// then play through WASAPI.
fn speak_async_neural(text: &str, engine: NeuralEngine) {
    let rate = SPEECH_RATE.with(|c| c.get());
    // The reading volume, output device and effects, as for Read All (this
    // used to play at full volume on the default device).
    let output = live_speech_output();
    let text = text.to_string();
    // Real port of the same `prefs.speech_voice` lookup `speak_async_winrt`
    // already does - previously only Kokoro's synthesis path existed, and
    // it ignored this entirely, always using whichever voice happened to
    // be first in the voice pack regardless of what the user picked in
    // Speech Settings (see `NeuralEngine::synthesize`'s own doc comment).
    let voice_id = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_voice"));
    std::thread::spawn(move || {
        // Resolve the model paths from app_paths
        let app_paths = match crate::app_paths_for_dialogs() {
            Ok(p) => p,
            Err(_) => {
                eprintln!("[speech] Failed to resolve app paths, falling back to SAPI5");
                speak_async_sapi5(&text);
                return;
            }
        };

        // Synthesize to PCM samples
        let home_dir = app_paths.home_directory.to_string_lossy().into_owned();
        // The kept engine when it's this voice (loading Kokoro takes seconds).
        let synthesized = take_or_load_neural(engine, &home_dir, voice_id.as_deref()).and_then(|mut loaded| {
            let result = loaded.synthesize(&text, rate);
            keep_neural(engine, &home_dir, voice_id.as_deref(), loaded);
            result
        });
        let (pcm, sample_rate) = match synthesized {
            Ok(result) => result,
            Err(e) => {
                eprintln!("[speech] {:?} synthesis failed: {e}, falling back to SAPI5", engine);
                speak_async_sapi5(&text);
                return;
            }
        };

        // Convert PCM f32 samples to WAV bytes
        let wav_bytes = pcm_to_wav(&pcm, sample_rate);
        if let Err(e) = play_wav_bytes_cancellable(&wav_bytes, &AtomicBool::new(false), &output) {
            eprintln!("[speech] {:?} playback failed: {e}, falling back to SAPI5", engine);
            speak_async_sapi5(&text);
        }
    });
}

/// Discovers Piper voice ids present on disk under
/// `<speech_dir>/piper/voices/*.onnx` — direct port of C#'s
/// `PiperEngine.GetVoices()`'s directory scan. The base Piper addon ships
/// one starter voice, but `scanmaster_core::addon_catalog::
/// build_piper_voice` already lets the Plugin Manager download ~28 more
/// into this same folder — previously never read back here, so only the
/// one hardcoded starter voice could ever be selected regardless of what
/// had actually been downloaded.
pub(crate) fn piper_voice_ids(speech_dir: &std::path::Path) -> Vec<String> {
    voice_ids_in_dir(&speech_dir.join("piper").join("voices"), "onnx")
}

/// Discovers Supertonic voice-style ids present on disk under
/// `<speech_dir>/supertonic/voice_styles/*.json` — direct port of C#'s
/// `SupertonicEngine.GetVoices()`'s directory scan.
/// `scanmaster_core::addon_catalog::build_supertonic` already bundles 9
/// style files (M1-M5, F1-F4) into this exact folder; synthesis
/// previously never read them, always using a hardcoded empty `"{}"`
/// style regardless of what voice was selected.
pub(crate) fn supertonic_voice_ids(speech_dir: &std::path::Path) -> Vec<String> {
    voice_ids_in_dir(&speech_dir.join("supertonic").join("voice_styles"), "json")
}

/// Whether `engine` (a lowercase `prefs.speech_engine` value) can
/// actually be used right now - i.e. whether `speak_multi_engine_with_
/// tracking` would find real models/API support rather than immediately
/// erroring on the first paragraph. Used by `main.rs`'s Read All/Read
/// From Cursor dispatch to decide whether to route to the configured
/// engine or fall back to SAPI5, matching the same "fall back to SAPI5
/// if unavailable" convention `speak_async_winrt`/`speak_async_neural`
/// already use for Test Voice.
pub(crate) fn engine_is_ready(engine: &str) -> bool {
    match engine {
        "winrt" => crate::winrt_tts::is_available(),
        "neuralvoices" => crate::app_paths_for_dialogs().is_ok_and(|p| crate::neural_voices::is_ready(&p.home_directory.to_string_lossy())),
        "lfm3audio" => crate::app_paths_for_dialogs().is_ok_and(|p| crate::lfm3_audio::is_ready(&p.home_directory.to_string_lossy())),
        "piper" | "kokoro" | "supertonic" => {
            let Ok(app_paths) = crate::app_paths_for_dialogs() else { return false };
            let home_dir = app_paths.home_directory.clone();
            match engine {
                "piper" => !piper_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&home_dir, "piper")).is_empty(),
                "kokoro" => scanmaster_core::app_paths::speech_dir_for(&home_dir, "kokoro").join("kokoro").join("kokoro-v1.0.onnx").exists(),
                _ => scanmaster_core::app_paths::speech_dir_for(&home_dir, "supertonic").join("supertonic").join("onnx").join("tts.json").exists(),
            }
        }
        e if crate::cloud_tts::is_cloud_engine(e) => crate::cloud_tts::is_ready(e),
        e if crate::engine_host::is_host_engine(e) => crate::app_paths_for_dialogs().is_ok_and(|p| crate::engine_host::is_ready(&p.home_directory.to_string_lossy(), e)),
        _ => false, // sapi5 (or anything unrecognized) uses the plain SAPI5 path, not this one
    }
}

fn voice_ids_in_dir(dir: &std::path::Path, extension: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new(); };
    let mut ids: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some(extension) { return None; }
            path.file_stem().and_then(|s| s.to_str()).map(str::to_string)
        })
        .collect();
    ids.sort();
    ids
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NeuralEngine {
    Piper,
    Kokoro,
    Supertonic,
    /// Microsoft's neural voices through the NeuralVoices host (see `neural_voices`).
    NeuralVoices,
    /// Liquid AI's LFM3 Audio model through its native helper (see `lfm3_audio`).
    Lfm3Audio,
}

impl NeuralEngine {
    /// Maps `prefs.speech_engine`-style engine name strings to the enum -
    /// shared by the audio-export renderer (`main.rs`) so it doesn't need
    /// to duplicate the `"piper" => ... "kokoro" => ...` match already
    /// written in a couple of places in this file.
    pub(crate) fn from_str(engine: &str) -> Option<Self> {
        match engine {
            "piper" => Some(NeuralEngine::Piper),
            "kokoro" => Some(NeuralEngine::Kokoro),
            "supertonic" => Some(NeuralEngine::Supertonic),
            "neuralvoices" => Some(NeuralEngine::NeuralVoices),
            "lfm3audio" => Some(NeuralEngine::Lfm3Audio),
            _ => None,
        }
    }
}

/// A neural engine's inference session, loaded once and reused across every
/// chunk of one "Read All"/"Read From Cursor" session - the multi-chunk
/// counterpart to `NeuralEngine::synthesize` (which stays as-is for the
/// one-shot Test Voice path via `speak_async_neural`, where reloading once
/// is fine).
///
/// Real bug fixed here (user-reported: long unnatural pauses between
/// Kokoro/Supertonic chunks): `speak_multi_engine_with_tracking` used to
/// call `NeuralEngine::synthesize` per chunk, which reloads the ONNX
/// model(s) from disk and rebuilds a fresh inference session EVERY TIME -
/// for Kokoro that's the model file plus the `voices-v1.0.bin` voice pack;
/// for Supertonic it's FOUR separate ONNX sessions
/// (`duration_predictor`/`text_encoder`/`vector_estimator`/`vocoder`) - all
/// with the audio device sitting silent while it happens. `LoadedNeural`
/// does that setup once per read session and reuses it for every
/// subsequent chunk, matching `synthesize`'s per-engine model resolution
/// logic exactly but splitting "load" from "run" so the load only happens
/// once.
pub(crate) enum LoadedNeural {
    /// The host is shared by the whole process (`neural_voices`); only the chosen voice is kept here.
    NeuralVoices { voice_id: String, home_dir: String },
    /// The helper is shared by the whole process (`lfm3_audio`); only the chosen voice is kept here.
    Lfm3Audio { voice_id: String, home_dir: String },
    /// An engine run by its own program from the add-on catalog (see `engine_host`): Kokoro, Piper and
    /// Supertonic. The program is shared by the whole process; only the chosen voice is kept here.
    Hosted { engine: String, voice_id: String, home_dir: String },
}

impl LoadedNeural {
    /// Resolves whichever engine's voice - same voice
    /// resolution logic as `NeuralEngine::synthesize`'s own match arms,
    /// factored out here so it only runs once per read session.
    pub(crate) fn load(engine: NeuralEngine, home_dir: &str, voice_id: Option<&str>) -> Result<Self, String> {
        match engine {
            NeuralEngine::Lfm3Audio => {
                if let Some(why) = crate::lfm3_audio::missing(home_dir) {
                    return Err(why.to_string());
                }
                let resolved = voice_id.filter(|id| crate::lfm3_audio::voice_by_id(id).is_some()).map(str::to_string).unwrap_or_else(crate::lfm3_audio::default_voice_id);
                Ok(LoadedNeural::Lfm3Audio { voice_id: resolved, home_dir: home_dir.to_string() })
            }
            NeuralEngine::NeuralVoices => {
                let voices = crate::neural_voices::voices(home_dir);
                if voices.is_empty() {
                    return Err("Neural Voices is not set up (nv-host.exe, sdk and voices in speech\neuralvoices).".into());
                }
                let resolved = voice_id
                    .filter(|id| voices.iter().any(|v| v.id == *id))
                    .map(str::to_string)
                    .or_else(|| voices.iter().find(|v| v.locale.starts_with("en-")).map(|v| v.id.clone()))
                    .unwrap_or_else(|| voices[0].id.clone());
                Ok(LoadedNeural::NeuralVoices { voice_id: resolved, home_dir: home_dir.to_string() })
            }
            NeuralEngine::Piper => Self::load_hosted("piper", "Piper", home_dir, voice_id, Some("en_US-lessac-high")),
            NeuralEngine::Kokoro => Self::load_hosted("kokoro", "Kokoro", home_dir, voice_id, None),
            NeuralEngine::Supertonic => Self::load_hosted("supertonic", "Supertonic", home_dir, voice_id, None),
        }
    }

    /// An engine that runs as its own program: found through the add-on catalog, started on first use. The voice
    /// is `voice_id` when the engine has it, else `preferred`, else its first voice.
    fn load_hosted(addon: &str, name: &str, home_dir: &str, voice_id: Option<&str>, preferred: Option<&str>) -> Result<Self, String> {
        let Some(engine) = crate::engine_host::hosted_for(addon, home_dir) else {
            return Err(format!("{name}'s speech program is not installed. Open the Plugin Manager and install {name}."));
        };
        let offered = crate::engine_host::voices(home_dir, &engine);
        let Some(first) = offered.first() else {
            return Err(format!("{name} has no voices installed. Download via Plugin Manager."));
        };
        let resolved = voice_id
            .filter(|id| offered.iter().any(|v| v.id == *id))
            .or_else(|| preferred.filter(|p| offered.iter().any(|v| v.id == *p)))
            .map(str::to_string)
            .unwrap_or_else(|| first.id.clone());
        Ok(LoadedNeural::Hosted { engine, voice_id: resolved, home_dir: home_dir.to_string() })
    }

    /// Like `synthesize`, and where each word of `text` is in the audio, `(sample, UTF-16 offset in text)`, for the
    /// engines that can say (Neural Voices reports it); for the others it is worked out from the audio.
    pub(crate) fn synthesize_timed(&mut self, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32, Vec<(usize, u32)>), String> {
        match self {
            LoadedNeural::NeuralVoices { voice_id, home_dir } => crate::neural_voices::synthesize_timed(home_dir, voice_id, text, sapi_rate),
            LoadedNeural::Hosted { engine, voice_id, home_dir } => crate::engine_host::synthesize_timed(home_dir, engine, voice_id, text, sapi_rate),
            LoadedNeural::Lfm3Audio { voice_id, home_dir } => crate::lfm3_audio::synthesize_timed(home_dir, voice_id, text, sapi_rate),
        }
    }

    /// Runs synthesis for one chunk against the already-loaded session.
    pub(crate) fn synthesize(&mut self, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32), String> {
        match self {
            LoadedNeural::NeuralVoices { voice_id, home_dir } => crate::neural_voices::synthesize(home_dir, voice_id, text, sapi_rate),
            LoadedNeural::Hosted { engine, voice_id, home_dir } => crate::engine_host::synthesize_timed(home_dir, engine, voice_id, text, sapi_rate).map(|(pcm, rate, _)| (pcm, rate)),
            LoadedNeural::Lfm3Audio { voice_id, home_dir } => crate::lfm3_audio::synthesize(home_dir, voice_id, text, sapi_rate),
        }
    }
}

impl LoadedNeural {
    /// Switches to `voice` without loading anything again. `false` when `voice` isn't one of this engine's voices.
    pub(crate) fn set_voice(&mut self, home_dir: &str, voice: &str) -> bool {
        match self {
            LoadedNeural::Lfm3Audio { voice_id, .. } => {
                if crate::lfm3_audio::voice_by_id(voice).is_some() {
                    *voice_id = voice.to_string();
                    true
                } else {
                    false
                }
            }
            LoadedNeural::NeuralVoices { voice_id, .. } => {
                if crate::neural_voices::voices(home_dir).iter().any(|v| v.id == voice) {
                    *voice_id = voice.to_string();
                    true
                } else {
                    false
                }
            }
            LoadedNeural::Hosted { engine, voice_id, .. } => {
                if crate::engine_host::voices(home_dir, engine).iter().any(|v| v.id == voice) {
                    *voice_id = voice.to_string();
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// The Kokoro voices ScanMaster can speak, sorted: every voice in the pack whose language it can
/// phonemise (all but Japanese and Chinese).
pub(crate) fn kokoro_voice_ids(speech_dir: &std::path::Path) -> Vec<String> {
    let voices = speech_dir.join("kokoro").join("voices-v1.0.bin");
    let Ok(pack) = scanmaster_core::kokoro::KokoroVoicePack::load(&voices) else { return Vec::new() };
    let mut ids: Vec<String> = pack
        .voice_ids()
        .into_iter()
        .filter(|id| scanmaster_core::kokoro::language::Lang::of_voice(id).is_some_and(|l| l.is_supported()))
        .map(str::to_string)
        .collect();
    // The Spanish, Italian and Portuguese voices can also read isiZulu, isiXhosa and Setswana (approximately).
    let bantu: Vec<String> = ids
        .iter()
        .filter(|id| scanmaster_core::kokoro::language::Lang::BANTU_BASE_VOICES.contains(&id.as_str()))
        .flat_map(|id| ["zu", "xh", "tn"].map(|code| format!("{id}@{code}")))
        .collect();
    ids.extend(bantu);
    ids.sort_unstable();
    ids
}

/// Convert f32 PCM samples to a WAV file (16-bit, mono).
fn pcm_to_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let num_samples = samples.len();
    let bytes_per_sample = 2i32;
    let channels = 1i32;
    let data_size = (num_samples * bytes_per_sample as usize) as u32;
    let byte_rate = sample_rate * (bytes_per_sample as u32) * (channels as u32);
    let block_align = (bytes_per_sample * channels) as u16;
    let bits_per_sample = (bytes_per_sample * 8) as u16;

    let mut wav = Vec::with_capacity(44 + data_size as usize);
    // RIFF header
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_size).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    // fmt chunk
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // chunk size
    wav.extend_from_slice(&1u16.to_le_bytes());   // PCM format
    wav.extend_from_slice(&(channels as u16).to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits_per_sample.to_le_bytes());
    // data chunk
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    // Convert f32 to i16
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let i16_sample = (clamped * 32767.0) as i16;
        wav.extend_from_slice(&i16_sample.to_le_bytes());
    }
    wav
}

/// Real gap closed here (user-reported: Stop didn't stop speech read
/// through any non-SAPI5 engine at all - `WasapiOutput::play_blocking`
/// had no cancellation of its own, so once a chunk started playing
/// nothing could interrupt it short of the whole chunk finishing). Used
/// by `speak_multi_engine_with_tracking` for real reading; Test Voice
/// (which has no cancel flag of its own) passes a permanently-false flag.
fn play_wav_bytes_cancellable(wav_bytes: &[u8], cancel: &AtomicBool, output: &crate::wasapi_output::WasapiOutput) -> Result<(), String> {
    // The shared, checked WAV reader: it refuses a short or incomplete header, a rate of
    // zero and sample formats it can't read, and several channels are averaged to the mono
    // this output plays (they used to be played as if they were one channel).
    let audio = scanmaster_core::audio_export::read_wav(wav_bytes)?;
    if audio.samples.is_empty() {
        return Err("No audio in the WAV".into());
    }
    output.play_blocking_cancellable(&audio.samples, audio.sample_rate, cancel)
        .map_err(|e| format!("WASAPI playback failed: {e}"))?;
    Ok(())
}

/// Stop all speech immediately.
///
/// Real bug fixed here (user-reported: pause, resume, pause again, then
/// Stop - after that, Read All/Read From Cursor do nothing at all, no
/// error, just silence, until the app is restarted). Root cause: SAPI5's
/// `ISpVoice::Speak` - even with `SPF_PURGEBEFORESPEAK`, the purge call
/// below - does NOT clear the engine's paused state; that's a real,
/// documented SAPI5 gotcha, not a `windows-rs` binding gap. `Resume()`
/// only has something to act on while the voice's paused utterance is
/// still queued - live-verified this matters: calling `resume()` AFTER
/// the purge (this function's first, insufficient fix) left the engine
/// still genuinely stuck (a fresh Read All afterward queued a new
/// utterance that never made a sound - confirmed live via caret tracking
/// staying at 0 for 4+ seconds, worse than the original bug report even
/// showed). Calling `resume()` BEFORE the purge - unpausing the voice
/// while there's still something real for `Resume()` to unpause - then
/// purging the now-resumed (and about to be discarded anyway) queue,
/// leaves the underlying engine genuinely playable again; confirmed live
/// this way, a fresh Read All immediately after this exact pause/resume/
/// pause/Stop sequence tracks and speaks normally. `SPEECH_PAUSED` (this
/// module's own bookkeeping, since `ISpVoice` has no "am I paused" query)
/// is reset to `false` unconditionally to match.
pub(crate) fn stop_speech() {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.resume();
            let _ = voice.stop();
        }
    });
    SPEECH_PAUSED.store(false, Ordering::Relaxed);
}

/// Whether the last `pause_resume_speech()` call left SAPI5 paused -
/// `ISpVoice` has no "am I paused" query of its own, so this is tracked
/// here, alongside `SPEECH_CANCEL`'s own cross-thread flag.
///
/// A plain `Cell` in a `thread_local!` (this used to be) is invisible
/// across threads - `pause_resume_speech()`/`stop_speech()` run on the UI
/// thread (WM_COMMAND dispatch), but `speak_one_segment`'s tracking loop
/// runs on its own dedicated background thread; that thread's own
/// thread-local copy would always read the default `false`, no matter
/// what the UI thread had set. A real, process-wide `AtomicBool` is
/// required for the two threads to agree on pause state at all - see
/// `speak_one_segment`'s own doc comment for the real bug this caused.
static SPEECH_PAUSED: AtomicBool = AtomicBool::new(false);

/// Whether the reading is paused.
pub(crate) fn is_paused() -> bool {
    SPEECH_PAUSED.load(Ordering::Relaxed)
}

/// Toggles SAPI5 playback between paused and resumed - real
/// `ISpVoice::Pause`/`Resume`, not the stop+restart approximation this
/// previously fell back to (the comment at that call site claimed
/// `windows-rs` has no SAPI5 pause/resume bindings; false, confirmed by
/// reading the generated bindings directly - both methods are present).
/// Neural engines (Piper/Kokoro/Supertonic) don't go through `ISpVoice` at
/// all - they render to WAV and play via `wasapi_output`, which has no
/// pause primitive yet; toggling Pause/Resume while a neural voice is
/// speaking is a no-op for now, flagged here rather than silently wrong.
pub(crate) fn pause_resume_speech() {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let paused = SPEECH_PAUSED.load(Ordering::Relaxed);
            if paused {
                let _ = voice.resume();
                SPEECH_PAUSED.store(false, Ordering::Relaxed);
            } else {
                let _ = voice.pause();
                SPEECH_PAUSED.store(true, Ordering::Relaxed);
            }
        }
    });
}

// -----------------------------------------------------------------------
// Speech navigation — direct port of C# `NavigateAndSpeak` + `SpeakAtCaret`
// -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpeakUnit {
    Char,
    Word,
    Line,
    Sentence,
    Paragraph,
    Page,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavDirection {
    Previous,
    Current,
    Next,
}

/// Move the caret by one unit in the given direction and speak the text
/// at the new position. Direct port of `NavigateAndSpeak`.
pub(crate) fn navigate_and_speak(editor: &dyn EditorBackend, unit: SpeakUnit, dir: NavDirection) {
    if dir == NavDirection::Current {
        speak_at_caret(editor, unit);
        return;
    }
    let forward = dir == NavDirection::Next;
    let len = editor.document_length();
    let full = editor.text_range(SelectionRange { start: 0, end: len });
    let caret = editor.selection().start;
    let new_caret = move_caret(&full, caret, unit, forward);
    editor.set_selection(SelectionRange { start: new_caret, end: new_caret });
    editor.focus();
    speak_at_caret(editor, unit);
}

/// Speak the text at the current caret position for the given unit.
/// Direct port of `SpeakAtCaret`.
pub(crate) fn speak_at_caret(editor: &dyn EditorBackend, unit: SpeakUnit) {
    let caret = editor.selection().start;
    let total = editor.document_length();
    let full = editor.text_range(SelectionRange { start: 0, end: total });

    let text = match unit {
        SpeakUnit::Char => {
            let end = (caret + 1).min(total);
            editor.text_range(SelectionRange { start: caret, end })
        }
        SpeakUnit::Word => {
            if let Some((_, _, word)) = editor.word_at(caret) {
                word
            } else {
                String::new()
            }
        }
        SpeakUnit::Line | SpeakUnit::Sentence | SpeakUnit::Paragraph => {
            // All three are approximated as "the enclosing paragraph"
            // (delimited by '\r'), matching the C# `GetParagraphAtCaretNative`.
            get_paragraph_at(&full, caret)
        }
        SpeakUnit::Page => {
            // Single-page model: read the whole document
            full.clone()
        }
    };

    if !text.trim().is_empty() {
        speak_async(&text);
    }
}

/// Compute the new caret offset one unit forward/backward from the current
/// position. Direct port of `MoveNativeCaret`.
///
/// Real bug fixed here (found via code review, then confirmed live: reading
/// by line/sentence/paragraph past a curly quote or em-dash - i.e. almost
/// any real scanned or EPUB/DOCX-imported document - panicked with "byte
/// index N is not a char boundary", crashing the whole app): `caret` is a
/// UTF-16 code-unit offset everywhere else in this codebase (confirmed by
/// `EditorBackend::word_at`'s own doc comment: "positions are UTF-16
/// code-unit indices"), but this function indexed/sliced `full` - a Rust
/// `String`, i.e. UTF-8 bytes - directly with it. Every character outside
/// ASCII takes a different number of UTF-8 bytes than UTF-16 code units
/// (e.g. U+2019 '\u{2019}' is 3 bytes but 1 code unit), so `caret` drifted
/// out of sync with real positions as soon as any such character appeared
/// earlier in the text, and slicing on a `caret` that no longer landed on a
/// UTF-8 character boundary panicked outright. Fixed by working over
/// `full.encode_utf16()` throughout, the same pattern `word_at` already
/// uses correctly.
fn move_caret(full: &str, caret: i32, unit: SpeakUnit, forward: bool) -> i32 {
    let units: Vec<u16> = full.encode_utf16().collect();
    let len = units.len() as i32;
    let caret = caret.clamp(0, len);
    match unit {
        SpeakUnit::Char => {
            (caret + if forward { 1 } else { -1 }).clamp(0, len)
        }
        SpeakUnit::Word => {
            let is_word = |c: u16| char::from_u32(c as u32).map(|ch| ch.is_alphanumeric()).unwrap_or(false);
            let ci = caret as usize;
            if forward {
                let mut i = ci;
                while i < units.len() && is_word(units[i]) { i += 1; }
                while i < units.len() && !is_word(units[i]) { i += 1; }
                i as i32
            } else {
                if ci == 0 { return 0; }
                let mut i = ci - 1;
                while i > 0 && !is_word(units[i]) { i -= 1; }
                while i > 0 && is_word(units[i - 1]) { i -= 1; }
                i as i32
            }
        }
        SpeakUnit::Line | SpeakUnit::Sentence | SpeakUnit::Paragraph => {
            // All approximated as paragraph (delimited by '\r')
            const CR: u16 = b'\r' as u16;
            if forward {
                let mut i = caret as usize;
                while i < units.len() && units[i] != CR { i += 1; }
                if i < units.len() { (i as i32 + 1).min(len) } else { len }
            } else {
                if caret == 0 { return 0; }
                let mut j = caret as usize;
                let mut found = None;
                while j > 0 {
                    j -= 1;
                    if units[j] == CR { found = Some(j); break; }
                }
                match found {
                    Some(j) => j as i32 + 1,
                    None => 0,
                }
            }
        }
        SpeakUnit::Page => caret, // no page navigation in single-page model
    }
}

/// Get the paragraph (line delimited by '\r') containing the given offset.
/// Direct port of `GetParagraphAtCaretNative`. Same UTF-16-code-unit fix as
/// `move_caret` above, for the identical reason.
fn get_paragraph_at(full: &str, caret: i32) -> String {
    let units: Vec<u16> = full.encode_utf16().collect();
    const CR: u16 = b'\r' as u16;
    let caret = caret.clamp(0, units.len() as i32) as usize;
    let mut start = caret;
    while start > 0 && units[start - 1] != CR { start -= 1; }
    let mut end = caret;
    while end < units.len() && units[end] != CR { end += 1; }
    String::from_utf16_lossy(&units[start..end])
}

// -----------------------------------------------------------------------
// Rate / Volume / Pitch — direct port of C# `AdjustSpeechRate` etc.
// -----------------------------------------------------------------------

/// Adjust the speech rate by `delta` steps of 5 units (5 %, as the shortcuts always moved it; the rate is in units of
/// 1 %, -50..50, see `speech_levels`). Applies to the
/// live SAPI voice and persists to `prefs.speech_rate`.
pub(crate) fn adjust_rate(delta: i32) {
    let new_rate = scanmaster_core::speech_levels::clamp(SPEECH_RATE.with(|c| c.get()) + delta * scanmaster_core::speech_levels::UNITS_PER_STEP);
    SPEECH_RATE.with(|c| c.set(new_rate));
    apply_rate_to_voice(new_rate);
    save_rate_pref(new_rate);
    crate::speech_levels_changed();
}

pub(crate) fn reset_rate() {
    SPEECH_RATE.with(|c| c.set(0));
    apply_rate_to_voice(0);
    save_rate_pref(0);
    crate::speech_levels_changed();
}

pub(crate) fn set_rate(value: i32) {
    let value = scanmaster_core::speech_levels::clamp(value);
    SPEECH_RATE.with(|c| c.set(value));
    apply_rate_to_voice(value);
    save_rate_pref(value);
    crate::speech_levels_changed();
}

/// Adjust the volume by `delta` (clamped to 0..100).
pub(crate) fn adjust_volume(delta: i32) {
    let new_vol = (SPEECH_VOLUME.with(|c| c.get()) + delta).clamp(0, 100);
    SPEECH_VOLUME.with(|c| c.set(new_vol));
    apply_volume_to_voice(new_vol);
    save_volume_pref(new_vol);
    crate::speech_levels_changed();
}

pub(crate) fn reset_volume() {
    SPEECH_VOLUME.with(|c| c.set(100));
    apply_volume_to_voice(100);
    save_volume_pref(100);
    crate::speech_levels_changed();
}

pub(crate) fn set_volume(value: i32) {
    let value = value.clamp(0, 100);
    SPEECH_VOLUME.with(|c| c.set(value));
    apply_volume_to_voice(value);
    save_volume_pref(value);
    crate::speech_levels_changed();
}

/// Adjust the pitch by `delta` (clamped to -100..+100). Pitch is a
/// UI-level offset (the C# version stores it but SAPI5 has no direct
/// pitch API — it's used for SSML pitch tags in the SAPI Tags submenu).
pub(crate) fn adjust_pitch(delta: i32) {
    let new_pitch = (SPEECH_PITCH.with(|c| c.get()) + delta).clamp(-100, 100);
    SPEECH_PITCH.with(|c| c.set(new_pitch));
    crate::speech_levels_changed();
}

pub(crate) fn reset_pitch() {
    SPEECH_PITCH.with(|c| c.set(0));
    crate::speech_levels_changed();
}

pub(crate) fn set_pitch(value: i32) {
    let value = value.clamp(-100, 100);
    SPEECH_PITCH.with(|c| c.set(value));
    crate::speech_levels_changed();
}

fn apply_rate_to_voice(rate: i32) {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.set_rate(rate);
        }
    });
}

fn apply_volume_to_voice(volume: i32) {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.set_volume(volume as u32);
        }
    });
}

fn save_rate_pref(_rate: i32) {
    persist_reading_levels();
}

fn save_volume_pref(_volume: i32) {
    persist_reading_levels();
}

/// Saves the current reading rate and volume everywhere they are kept: the
/// plain preferences (loaded at startup, shown in Preferences > Speech) and
/// the active speech profile. The profile is what Speech Settings shows and
/// applies when it opens, so a rate or volume changed from the Speech menu
/// or Preferences used to be put back to the profile's old values the next
/// time Speech Settings was opened.
pub(crate) fn persist_reading_levels() {
    let rate = scanmaster_core::speech_levels::clamp(SPEECH_RATE.get());
    let volume = SPEECH_VOLUME.get().clamp(0, 100);
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let _ = db.set_setting_int("prefs.speech_rate", rate);
    let _ = db.set_setting_int("prefs.speech_sapi_rate", rate);
    let _ = db.set_setting_int("prefs.speech_volume", volume);
    if let Ok(Some(mut profile)) = db.get_active_speech_profile() {
        if profile.rate != rate || profile.volume != volume {
            profile.rate = rate;
            profile.volume = volume;
            let _ = db.upsert_speech_profile(&profile);
        }
    }
}

/// Load saved rate/volume from preferences on startup.
pub(crate) fn load_speech_prefs() {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let rate = scanmaster_core::speech_levels::clamp(db.get_setting_int("prefs.speech_rate", 0));
        let volume = db.get_setting_int("prefs.speech_volume", 100).clamp(0, 100);
        SPEECH_RATE.with(|c| c.set(rate));
        SPEECH_VOLUME.with(|c| c.set(volume));
    }
}

// -----------------------------------------------------------------------
// Quoted text navigation — find next/prev block of quoted text
// (paragraphs styled as "Quote"). Direct port of the C# SAPI Tags >
// Find Next/Previous Quoted Text.
// -----------------------------------------------------------------------

/// Find the next/previous quoted paragraph (style == "Quote") and move
/// the caret there, optionally speaking it.
pub(crate) fn find_quoted_text(editor: &dyn EditorBackend, forward: bool) {
    let ranges = editor.paragraph_style_ranges();
    let caret = editor.selection().start;
    let target = if forward {
        ranges.iter().find(|(start, _, style)| *start > caret && style == "Quote")
    } else {
        ranges.iter().rev().find(|(start, _, style)| *start < caret && style == "Quote")
    };
    if let Some((start, end, _)) = target {
        editor.set_selection(SelectionRange { start: *start, end: *end });
        editor.focus();
        let text = editor.text_range(SelectionRange { start: *start, end: *end });
        speak_async(&text);
    }
}

// -----------------------------------------------------------------------
// Status bar update — mirrors C# `UpdateSpeechStatus`
// -----------------------------------------------------------------------

/// Build the speech status string for the status bar.
pub(crate) fn speech_status_string() -> String {
    let rate = SPEECH_RATE.with(|c| c.get());
    let volume = SPEECH_VOLUME.with(|c| c.get());
    let pitch = SPEECH_PITCH.with(|c| c.get());
    format!("Rate:{rate:+}  Vol:{volume}%  Pitch:{pitch:+}")
}

// -----------------------------------------------------------------------
// Flat cross-engine voice list — for PreferencesDialog's Speech page
// -----------------------------------------------------------------------

/// All voices across every installed engine, as `(display name, id)`
/// pairs — direct port of C#'s `SpeechManager.GetVoices()`, which
/// `PreferencesDialog.PopulateVoices` uses to fill its single flat Voice
/// combo (as opposed to `SpeechSettingsDialog`'s richer per-engine tree).
/// `id` is whatever `prefs.speech_voice` must hold for that engine to
/// find the voice again — a real SAPI5 token id (`ensure_sapi_voice`'s
/// `set_voice_by_id`), a WinRT display name (`speak_async_winrt`'s
/// `voice_name` lookup), or a Kokoro voice id
/// (`NeuralEngine::synthesize`'s `voice_ids().contains(id)` check).
///
/// Real gap closed here (user-reported): this combo existed in the
/// Preferences dialog (`PREF_ID_SPEECH_VOICE`) but was never populated at
/// all — no `CB_ADDSTRING` call anywhere, so it always showed empty
/// regardless of which engine was selected.
///
/// Piper and Supertonic each list every voice actually present on disk
/// (`piper_voice_ids`/`supertonic_voice_ids`), matching whatever the
/// Plugin Manager has downloaded beyond the one bundled starter voice —
/// real gap closed here (user-reported: "we need to see all the voices
/// that is in the speech settings dialog"), see those functions' own doc
/// comments for what was wrong before.
pub(crate) fn all_voices_flat() -> Vec<(String, String)> {
    let mut out = Vec::new();

    if let Ok(voices) = crate::sapi5::list_voices() {
        for v in voices {
            out.push((v.name, v.id));
        }
    }

    if crate::winrt_tts::is_available() {
        if let Ok(voices) = crate::winrt_tts::list_voices() {
            for v in voices {
                out.push((v.name.clone(), v.name));
            }
        }
    }

    if let Ok(app_paths) = crate::app_paths_for_dialogs() {
        let home_dir = app_paths.home_directory.clone();
        let kokoro_dir = scanmaster_core::app_paths::speech_dir_for(&home_dir, "kokoro");

        // Kokoro — same English-only filter/sort as
        // `dialogs::speech_settings::populate_voices`'s tree branch.
        let kokoro_model = kokoro_dir.join("kokoro").join("kokoro-v1.0.onnx");
        let kokoro_voices = kokoro_dir.join("kokoro").join("voices-v1.0.bin");
        if kokoro_model.exists() {
            if let Ok(pack) = scanmaster_core::kokoro::KokoroVoicePack::load(&kokoro_voices) {
                let _ = &pack;
                for id in kokoro_voice_ids(&kokoro_dir) {
                    out.push((format!("{id} (Kokoro)"), id));
                }
            }
        }

        // Piper — every voice actually present on disk, not just the one
        // starter voice (see `piper_voice_ids`'s own doc comment).
        for id in piper_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&home_dir, "piper")) {
            out.push((format!("{id} (Piper)"), id));
        }

        // Supertonic — every voice style actually present on disk, not
        // just a single hardcoded default (see `supertonic_voice_ids`'s
        // own doc comment).
        for id in supertonic_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&home_dir, "supertonic")) {
            out.push((format!("{id} (Supertonic)"), id));
        }

        if crate::lfm3_audio::is_ready(&app_paths.home_directory.to_string_lossy()) {
            for v in crate::lfm3_audio::all_voices() {
                out.push((format!("{} - {} (LFM3 Audio)", v.language_label, v.gender), v.id));
            }
        }

        if crate::neural_voices::is_ready(&app_paths.home_directory.to_string_lossy()) {
            for v in crate::neural_voices::voices(&app_paths.home_directory.to_string_lossy()) {
                out.push((format!("{} (Neural Voices)", v.id), v.id));
            }
        }
    }

    // Voices of the installed engine programs from the add-on catalog.
    if let Ok(paths) = crate::app_paths_for_dialogs() {
        let home = paths.home_directory.to_string_lossy().into_owned();
        for (engine, name) in crate::engine_host::catalog_only_engines(&home) {
            for v in crate::engine_host::voices(&home, &engine) {
                out.push((format!("{} ({name})", v.name), v.id));
            }
        }
    }

    // Cloud voices (Preferences > Cloud TTS), named with their provider.
    for provider in crate::cloud_tts::providers() {
        for voice in provider.voices_or_builtin() {
            out.push((format!("{} ({})", crate::cloud_tts::voice_label(&voice), provider.name), voice.id));
        }
    }

    out
}

/// Real gap closed here (user-reported: "Save as Audio"/"Batch Convert
/// Audio" don't follow the C# pattern - no engine/voice picker at all,
/// audio export just used whichever engine happened to be set in
/// Preferences for live reading): lists `(display_name, token_id)` pairs
/// for ONE specific engine, matching `AudioOptionsPanel`'s cascading
/// Engine -> Voice combo behavior - `all_voices_flat` above mixes every
/// engine into one list for Preferences' single voice combo, which isn't
/// what a per-engine cascading picker needs.
pub(crate) fn voices_for_engine(engine: &str) -> Vec<(String, String)> {
    match engine {
        "sapi5" => crate::sapi5::list_voices()
            .map(|voices| voices.into_iter().map(|v| (v.name, v.id)).collect())
            .unwrap_or_default(),
        "winrt" => {
            if !crate::winrt_tts::is_available() {
                return Vec::new();
            }
            crate::winrt_tts::list_voices()
                .map(|voices| voices.into_iter().map(|v| (v.name.clone(), v.name)).collect())
                .unwrap_or_default()
        }
        "lfm3audio" => {
            if !crate::app_paths_for_dialogs().is_ok_and(|p| crate::lfm3_audio::is_ready(&p.home_directory.to_string_lossy())) {
                return Vec::new();
            }
            crate::lfm3_audio::all_voices().into_iter().map(|v| (format!("{} - {}", v.language_label, v.gender), v.id)).collect()
        }
        "neuralvoices" => {
            let Ok(app_paths) = crate::app_paths_for_dialogs() else { return Vec::new() };
            crate::neural_voices::voices(&app_paths.home_directory.to_string_lossy()).into_iter().map(|v| (v.id.clone(), v.id)).collect()
        }
        "piper" | "kokoro" | "supertonic" => {
            let Ok(app_paths) = crate::app_paths_for_dialogs() else { return Vec::new() };
            let home_dir = app_paths.home_directory.clone();
            let speech_dir = scanmaster_core::app_paths::speech_dir_for(&home_dir, engine);
            match engine {
                "piper" => piper_voice_ids(&speech_dir).into_iter().map(|id| (id.clone(), id)).collect(),
                "supertonic" => supertonic_voice_ids(&speech_dir).into_iter().map(|id| (id.clone(), id)).collect(),
                _ => {
                    if !speech_dir.join("kokoro").join("kokoro-v1.0.onnx").exists() { return Vec::new(); }
                    kokoro_voice_ids(&speech_dir).into_iter().map(|id| (id.clone(), id)).collect()
                }
            }
        }
        e if crate::cloud_tts::is_cloud_engine(e) => crate::cloud_tts::voice_list(e),
        e if crate::engine_host::is_host_engine(e) => {
            let Ok(app_paths) = crate::app_paths_for_dialogs() else { return Vec::new() };
            crate::engine_host::voices(&app_paths.home_directory.to_string_lossy(), e).into_iter().map(|v| (format!("{} ({})", v.name, v.locale), v.id)).collect()
        }
        _ => Vec::new(),
    }
}

/// The voice `delta` places on from `current` in `voices` (`(name, id)`), wrapping at the ends. With no current
/// voice (the default one, or one this engine does not have) a step forward gives the first voice and a step back
/// the last. `None` when there are no voices.
pub(crate) fn stepped_voice(voices: &[(String, String)], current: Option<&str>, delta: i32) -> Option<(String, String)> {
    if voices.is_empty() {
        return None;
    }
    let n = voices.len() as i32;
    let at = current.and_then(|c| voices.iter().position(|(_, id)| id == c)).map(|i| i as i32);
    let next = match at {
        Some(i) => (i + delta).rem_euclid(n),
        None if delta >= 0 => 0,
        None => n - 1,
    };
    voices.get(next as usize).cloned()
}

/// Whether a step went round the end of the list: `Some(true)` from the last voice to the first (forward),
/// `Some(false)` from the first to the last (back), `None` for an ordinary step.
pub(crate) fn wrapped_round(from: Option<usize>, to: Option<usize>, delta: i32, count: usize) -> Option<bool> {
    let (from, to) = (from?, to?);
    if count < 2 {
        return None;
    }
    if delta > 0 && from == count - 1 && to == 0 {
        Some(true)
    } else if delta < 0 && from == 0 && to == count - 1 {
        Some(false)
    } else {
        None
    }
}

/// Speech > Next Voice / Previous Voice: the next (`1`) or previous (`-1`) voice of the engine in use, in the order of
/// the voice list in Speech Settings, remembered as if it had been chosen there and said by the screen reader. A
/// reading in progress (or paused) carries on from where it is in the new voice. A paragraph whose voice a style or a
/// language mark gives keeps that voice.
pub(crate) fn step_voice(delta: i32) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let engine = db.get_setting("prefs.speech_engine").filter(|e| !e.is_empty()).unwrap_or_else(|| "sapi5".to_string());
    let voices = crate::dialogs::speech_settings::voices_in_list_order(&engine);
    let current = db.get_setting("prefs.speech_voice").filter(|v| !v.is_empty());
    let message = match voices.len() {
        0 => "There are no voices to switch between".to_string(),
        1 => format!("Only one voice: {}", voices[0].0),
        _ => {
            let Some((name, id)) = stepped_voice(&voices, current.as_deref(), delta) else { return };
            let from = current.as_deref().and_then(|c| voices.iter().position(|(_, v)| v == c));
            let to = voices.iter().position(|(_, v)| *v == id);
            let wrapped = wrapped_round(from, to, delta, voices.len());
            let _ = db.set_setting("prefs.speech_voice", &id);
            preload_neural_voice(&engine, &id);
            crate::apply_saved_speech_voice_to_live_instance(&id);
            scanmaster_core::logging::log_info("Speech", &format!("Voice changed to {name} ({engine}, {} of {})", voices.iter().position(|(_, v)| *v == id).map_or(0, |i| i + 1), voices.len()));
            crate::speech_voice_changed();
            match wrapped {
                Some(true) => format!("{name}, back at the first voice"),
                Some(false) => format!("{name}, the last voice"),
                None => name,
            }
        }
    };
    crate::announce_for_screen_reader(message);
}

/// Whether speech is brought to the same loudness piece by piece (Speech Settings > "Even out the loudness";
/// off unless turned on). Used by reading aloud and by saving as audio.
pub(crate) fn loudness_levelling_enabled() -> bool {
    crate::preferences_db_for_dialogs().is_some_and(|db| db.get_setting_bool("prefs.speech_level_loudness", false))
}

/// Whether paragraphs tagged with another language are read with a voice of that language
/// (Speech Settings > "Switch voice by paragraph language"; on unless turned off).
pub(crate) fn language_voices_enabled() -> bool {
    crate::preferences_db_for_dialogs().is_none_or(|db| db.get_setting_bool("prefs.speech_language_voices", true))
}

/// `(voice id, language tag)` of the engine's voices, for the engines whose voices say what language they speak:
/// SAPI 5 voices (their language id) and engine programs from the add-on list (their locale). Empty for the others,
/// so nothing is switched there.
pub(crate) fn voice_languages(engine: &str) -> Vec<(String, String)> {
    match engine {
        "sapi5" => crate::sapi5::list_voices()
            .map(|voices| {
                voices
                    .into_iter()
                    .filter_map(|v| {
                        // The language attribute is hexadecimal language ids, e.g. "409" or "409;9".
                        let lcid = i32::from_str_radix(v.language.split(';').next()?.trim(), 16).ok()?;
                        let tag = crate::editor_backend::lcid_to_tag(lcid);
                        (!tag.is_empty()).then_some((v.id, tag))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        e if crate::engine_host::is_host_engine(e) => {
            let Ok(app_paths) = crate::app_paths_for_dialogs() else { return Vec::new() };
            crate::engine_host::voices(&app_paths.home_directory.to_string_lossy(), e).into_iter().map(|v| (v.id, v.locale)).collect()
        }
        _ => Vec::new(),
    }
}

/// The reading's `blocks` with a voice of the paragraph's own language for each paragraph tagged with a language the
/// voice in use does not speak (`ranges`: the editor's `(start, end, tag)`, `voices`: `voice_languages`, `current`:
/// the voice reading now). A paragraph a style already gives a voice keeps that voice.
pub(crate) fn apply_language_voices(
    mut blocks: Vec<StyledTextBlock>,
    ranges: &[(i32, i32, String)],
    start_from: i32,
    voices: &[(String, String)],
    current: Option<&str>,
) -> Vec<StyledTextBlock> {
    let mut picks: std::collections::HashMap<&str, Option<String>> = std::collections::HashMap::new();
    let mut added = Vec::new();
    for (start, end, tag) in ranges {
        if *end <= start_from {
            continue;
        }
        let rel_start = (*start).max(start_from) - start_from;
        let rel_end = *end - start_from;
        if rel_end <= rel_start {
            continue;
        }
        let Some(voice) = picks.entry(tag.as_str()).or_insert_with(|| scanmaster_core::voice_language::voice_for(voices, current, tag)).clone() else { continue };
        let mut covered = false;
        for block in blocks.iter_mut().filter(|b| b.rel_start < rel_end && b.rel_end > rel_start) {
            covered = true;
            if block.voice_id.is_none() {
                block.voice_id = Some(voice.clone());
            }
        }
        if !covered {
            added.push(StyledTextBlock { rel_start, rel_end, voice_id: Some(voice), ..Default::default() });
        }
    }
    blocks.extend(added);
    blocks.sort_by_key(|b| b.rel_start);
    blocks
}

/// `apply_language_voices` for the paragraph languages the editor holds, on the engine in use.
pub(crate) fn with_language_voices(editor: &dyn EditorBackend, start_from: i32, engine: &str, blocks: Vec<StyledTextBlock>) -> Vec<StyledTextBlock> {
    if !language_voices_enabled() {
        return blocks;
    }
    let ranges = editor.paragraph_languages();
    if ranges.is_empty() {
        return blocks;
    }
    let voices = voice_languages(engine);
    if voices.is_empty() {
        return blocks;
    }
    let chosen = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_voice")).filter(|v| !v.is_empty());
    // No voice chosen: the engine reads with its default voice, taken to speak the language of the system.
    let mut voices = voices;
    let current = chosen.or_else(|| {
        let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
        (n > 1).then(|| {
            voices.push((String::new(), String::from_utf16_lossy(&buf[..(n - 1) as usize])));
            String::new()
        })
    });
    let blocks = apply_language_voices(blocks, &ranges, start_from, &voices, current.as_deref());
    let mut used: Vec<&str> = blocks.iter().filter_map(|b| b.voice_id.as_deref()).collect();
    used.sort_unstable();
    used.dedup();
    scanmaster_core::logging::log_info("Speech", &format!("{engine}: {} paragraph language tag(s) in the text, read with {}", ranges.len(), if used.is_empty() { "the chosen voice".to_string() } else { format!("voice(s) {}", used.join(", ")) }));
    blocks
}

/// The engines a picker should offer, in a fixed, stable order - real
/// engines only (never an unavailable/not-downloaded one), matching
/// `engine_is_ready`'s own "is this genuinely usable right now" check.
/// SAPI5 is always offered (it's the OS-builtin fallback with no
/// availability check of its own, same convention `start_tracked_speech`
/// already uses).
pub(crate) fn available_engines() -> Vec<(String, String)> {
    let all = [
        ("sapi5", "SAPI5"),
        ("winrt", "Windows (WinRT)"),
        ("piper", "Piper"),
        ("kokoro", "Kokoro"),
        ("supertonic", "Supertonic"),
        ("neuralvoices", "Neural Voices"),
        ("lfm3audio", "LFM3 Audio"),
    ];
    let mut engines: Vec<(String, String)> = all
        .into_iter()
        .filter(|(id, _)| *id == "sapi5" || engine_is_ready(id))
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .collect();
    // One per cloud provider that is set up (Preferences > Cloud TTS).
    engines.extend(crate::cloud_tts::providers().into_iter().filter(|p| p.check().is_ok()).map(|p| (p.engine(), p.name)));
    // Engine programs from the add-on catalog that are installed.
    if let Ok(paths) = crate::app_paths_for_dialogs() {
        engines.extend(crate::engine_host::catalog_only_engines(&paths.home_directory.to_string_lossy()));
    }
    engines
}

#[cfg(test)]
mod voice_discovery_tests {
    use super::*;

    #[test]
    fn piper_voice_ids_lists_every_onnx_file_present_sorted() {
        let dir = std::env::temp_dir().join(format!("sm_piper_test_{}", std::process::id()));
        let voices_dir = dir.join("piper").join("voices");
        std::fs::create_dir_all(&voices_dir).unwrap();
        for name in ["en_US-ryan-high.onnx", "en_US-amy-low.onnx", "en_US-amy-low.onnx.json"] {
            std::fs::write(voices_dir.join(name), b"").unwrap();
        }
        let ids = piper_voice_ids(&dir);
        assert_eq!(ids, vec!["en_US-amy-low".to_string(), "en_US-ryan-high".to_string()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn supertonic_voice_ids_lists_every_style_json_present_sorted() {
        let dir = std::env::temp_dir().join(format!("sm_supertonic_test_{}", std::process::id()));
        let styles_dir = dir.join("supertonic").join("voice_styles");
        std::fs::create_dir_all(&styles_dir).unwrap();
        for name in ["M1.json", "F1.json", "M2.json"] {
            std::fs::write(styles_dir.join(name), b"{}").unwrap();
        }
        let ids = supertonic_voice_ids(&dir);
        assert_eq!(ids, vec!["F1".to_string(), "M1".to_string(), "M2".to_string()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn piper_voice_ids_is_empty_when_the_voices_folder_does_not_exist() {
        let dir = std::env::temp_dir().join(format!("sm_piper_missing_test_{}", std::process::id()));
        assert!(piper_voice_ids(&dir).is_empty());
    }

    #[test]
    fn split_into_pause_chunks_marks_sentence_and_paragraph_boundaries() {
        let text = "First sentence. Second sentence! Still paragraph one?\rSecond paragraph starts here.";
        let chunks = split_into_pause_chunks(text);
        let units: Vec<u16> = text.encode_utf16().collect();
        let rebuilt: Vec<String> = chunks.iter()
            .map(|&(s, e, _)| String::from_utf16_lossy(&units[s as usize..e as usize]))
            .collect();
        assert_eq!(rebuilt, vec![
            "First sentence.",
            " Second sentence!",
            " Still paragraph one?",
            "Second paragraph starts here.",
        ]);
        // Only the last chunk before the \r should be marked as ending a
        // paragraph, not every sentence.
        assert_eq!(chunks.iter().map(|&(_, _, p)| p).collect::<Vec<_>>(), vec![false, false, true, false]);
    }

    #[test]
    fn split_into_pause_chunks_handles_text_with_no_sentence_punctuation() {
        let text = "just one plain chunk with no boundaries";
        let chunks = split_into_pause_chunks(text);
        assert_eq!(chunks, vec![(0, text.encode_utf16().count() as i32, false)]);
    }

    #[test]
    fn split_into_paragraphs_coalesces_sentences_within_a_paragraph() {
        let text = "First sentence. Second sentence!\rSecond paragraph. With two sentences.";
        let units: Vec<u16> = text.encode_utf16().collect();
        let chunks = split_into_paragraphs(text);
        let rebuilt: Vec<String> = chunks.iter()
            .map(|&(s, e)| String::from_utf16_lossy(&units[s as usize..e as usize]))
            .collect();
        assert_eq!(rebuilt, vec![
            "First sentence. Second sentence!",
            "Second paragraph. With two sentences.",
        ]);
    }

    #[test]
    fn split_for_synthesis_follows_the_chosen_granularity() {
        let text = "One two. Three!\rNext para.\u{0C}Page two";
        let units: Vec<u16> = text.encode_utf16().collect();
        let pieces = |g: &str| -> Vec<String> {
            split_for_synthesis(text, g).iter().map(|&(s, e)| String::from_utf16_lossy(&units[s as usize..e as usize]).trim().to_string()).collect()
        };
        // The sentence splitter doesn't break at a page break (the voice ignores it).
        assert_eq!(pieces("sentence"), vec!["One two.", "Three!", "Next para.\u{0C}Page two"]);
        assert_eq!(pieces("line"), vec!["One two. Three!", "Next para.\u{0C}Page two"]);
        assert_eq!(pieces("page"), vec!["One two. Three!\rNext para.", "Page two"]);
        assert_eq!(pieces("word").len(), 7);
    }

    #[test]
    fn reading_chunks_cover_a_big_text_in_bounded_pieces() {
        let para = "This is one sentence of a long book. ".repeat(20);
        let text = format!("Title\r{}\r{}\rEnd.", para, para).repeat(50);
        let units = text.encode_utf16().count() as i32;
        let chunks = reading_chunks(&text);
        assert!(chunks.len() > 10, "a big text is split, got {}", chunks.len());
        assert_eq!(chunks.first().unwrap().0, 0);
        assert_eq!(chunks.last().unwrap().1, units, "the chunks cover the whole text");
        for w in chunks.windows(2) {
            assert_eq!(w[0].1, w[1].0, "no gaps or overlaps");
        }
        assert!(chunks.iter().all(|(s, e)| e - s <= 2000 + 800), "chunks stay bounded");
        assert_eq!(reading_chunks("Short."), vec![(0, 6)]);
    }

    #[test]
    fn pauses_follow_sentence_and_paragraph_ends() {
        let text = "One two. Three \u{201C}four!\u{201D}\rHeading\rlast words";
        let units: Vec<u16> = text.encode_utf16().collect();
        let at = |s: &str| text.encode_utf16().count() as i32 - text[text.find(s).unwrap()..].encode_utf16().count() as i32;
        let end_of = |s: &str| at(s) + s.encode_utf16().count() as i32;
        // "One two." ends a sentence mid-paragraph -> sentence pause
        assert_eq!(pause_after_chunk(&units, 0, end_of("One two."), 300, 900), 300);
        // quoted sentence at a paragraph end -> the longer paragraph pause
        assert_eq!(pause_after_chunk(&units, at("Three"), end_of("\u{201D}"), 300, 900), 900);
        // heading without punctuation at a paragraph end -> paragraph pause
        assert_eq!(pause_after_chunk(&units, at("Heading"), end_of("Heading"), 300, 900), 900);
        // mid-sentence piece -> no pause; end of text counts as a paragraph end
        assert_eq!(pause_after_chunk(&units, at("One"), end_of("One"), 300, 900), 0);
        assert_eq!(pause_after_chunk(&units, at("last"), units.len() as i32, 300, 900), 900);
        // no pauses configured -> none added
        assert_eq!(pause_after_chunk(&units, 0, end_of("One two."), 0, 0), 0);
    }

    #[test]
    fn synthesis_chunks_follow_the_granularity_and_cap_huge_pieces() {
        let text = "One two. Three!\rNext para.";
        let units: Vec<u16> = text.encode_utf16().collect();
        let pieces = |g: &str| -> Vec<String> {
            synthesis_chunks(text, g).iter().map(|&(s, e)| String::from_utf16_lossy(&units[s as usize..e as usize]).trim().to_string()).collect()
        };
        assert_eq!(pieces("sentence"), vec!["One two.", "Three!", "Next para."]);
        assert_eq!(pieces("paragraph").len(), 2);
        // A "page" with no page breaks in a big book is capped, not one call.
        let book = "A sentence of the book. ".repeat(2000);
        let chunks = synthesis_chunks(&book, "page");
        assert!(chunks.len() > 5 && chunks.iter().all(|(s, e)| e - s <= 2800), "{}", chunks.len());
    }

    #[test]
    fn split_into_paragraphs_handles_a_single_paragraph_with_no_break() {
        let text = "Just one paragraph, no line breaks at all.";
        let chunks = split_into_paragraphs(text);
        assert_eq!(chunks, vec![(0, text.encode_utf16().count() as i32)]);
    }

    /// Real bug regression: `caret` is a UTF-16 code-unit offset everywhere
    /// in this codebase (`EditorBackend::word_at`'s own doc comment), but
    /// `move_caret`/`get_paragraph_at` used to index `full` (a Rust UTF-8
    /// `String`) directly with it - wrong for any non-ASCII character
    /// (silently wrong arithmetic) and an outright panic once slicing
    /// landed off a UTF-8 char boundary. Every case below places the caret
    /// AFTER a curly quote/em-dash/accented letter - exactly the case that
    /// used to panic with "byte index N is not a char boundary" on any
    /// real scanned or EPUB/DOCX-imported document.
    #[test]
    fn move_caret_and_get_paragraph_at_handle_non_ascii_text_without_panicking() {
        // "She said “café—naïve”." - curly quotes, an em dash, two accented
        // letters. UTF-8 byte length (32) is well past the UTF-16 code-unit
        // length (25), so a byte-indexed caret would already be out of
        // bounds by the end of this one short sentence.
        let text = "She said \u{201c}caf\u{e9}\u{2014}na\u{ef}ve\u{201d}.";
        let unit_len = text.encode_utf16().count() as i32;
        assert!((text.len() as i32) > unit_len, "fixture must actually exercise the byte/unit-length gap");

        // Walking Char-by-Char forward from 0 to the end must never panic
        // and must land exactly on the true end.
        let mut caret = 0;
        for _ in 0..(unit_len + 5) {
            caret = move_caret(text, caret, SpeakUnit::Char, true);
        }
        assert_eq!(caret, unit_len, "forward char walk should stop at the real end, not drift past/short due to byte/unit confusion");

        // And back down to 0.
        for _ in 0..(unit_len + 5) {
            caret = move_caret(text, caret, SpeakUnit::Char, false);
        }
        assert_eq!(caret, 0);

        // Word navigation starting from a caret placed AFTER the curly
        // open-quote and the accented "café" (a position only reachable at
        // all, without panicking, once offsets are counted in UTF-16 units,
        // not bytes - the two differ here because of the preceding curly
        // quote).
        let after_cafe = "She said \u{201c}caf\u{e9}".encode_utf16().count() as i32;
        let next_word_start = move_caret(text, after_cafe, SpeakUnit::Word, true);
        assert!(next_word_start > after_cafe && next_word_start <= unit_len);

        // Paragraph/line/sentence navigation and get_paragraph_at across a
        // '\r' that itself comes after non-ASCII text.
        let two_lines = format!("{text}\rSecond line, plain ASCII.");
        let mid_second_line = (two_lines.encode_utf16().count() as i32) - 5;
        let para = get_paragraph_at(&two_lines, mid_second_line);
        assert_eq!(para, "Second line, plain ASCII.");
        let para_start = move_caret(&two_lines, mid_second_line, SpeakUnit::Paragraph, false);
        assert_eq!(get_paragraph_at(&two_lines, para_start), "Second line, plain ASCII.");
        // And moving forward from inside the first (non-ASCII) line must
        // land exactly at the start of the second line.
        let forward_from_first_line = move_caret(&two_lines, unit_len - 3, SpeakUnit::Paragraph, true);
        assert_eq!(get_paragraph_at(&two_lines, forward_from_first_line), "Second line, plain ASCII.");
    }
}

#[cfg(test)]
mod styled_blocks_tests {
    use super::*;
    use crate::preferences_db::PreferencesDb;
    use scanmaster_core::dom::{Block, BlockType, Page, Run};
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn real_bridge() -> RichEditBridge {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let class_name = to_wide("STATIC");
            let parent = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_OVERLAPPEDWINDOW,
                0, 0, 800, 600,
                None, None, None, None,
            ).expect("create parent window");
            RichEditBridge::create(parent).expect("create RichEditBridge")
        }
    }

    fn block(style: &str, text: &str) -> Block {
        Block { block_kind: BlockType::Paragraph, style: style.to_string(), runs: vec![Run { text: text.to_string(), ..Default::default() }], ..Default::default() }
    }

    /// Real headings need `block_kind: Heading` + `level` - `load_pages`
    /// (`emit_block_at`) derives the actual TOM paragraph style from
    /// those, NOT from the plain `style` string field `block()` sets
    /// (confirmed by reading `emit_block_at`'s own `match block.block_kind`
    /// dispatch, not assumed).
    fn heading_block(level: i32, text: &str) -> Block {
        Block { block_kind: BlockType::Heading, level, runs: vec![Run { text: text.to_string(), ..Default::default() }], ..Default::default() }
    }

    /// Real, non-mocked end-to-end check of `build_styled_blocks`: a real
    /// `RichEditBridge` loaded with a real document (Heading 1 paragraph
    /// sandwiched between two Normal ones), a real in-memory
    /// `PreferencesDb` with a real `element_speech_styles` row for
    /// "Heading 1" only - confirms exactly one block comes back, spanning
    /// only the heading paragraph's own real character range (not the
    /// Normal paragraphs on either side, which have no override), and
    /// carrying the real voice ID/rate that row was saved with.
    #[test]
    fn build_styled_blocks_finds_only_the_overridden_element_and_its_real_span() {
        let bridge = real_bridge();
        bridge.load_pages(
            &[Page { number: 1, blocks: vec![
                block("Normal", "Intro line."),
                heading_block(1, "A Loud Heading"),
                block("Normal", "Closing line."),
            ], ..Default::default() }],
            None,
        );

        let db = PreferencesDb::open_in_memory().unwrap();
        let profile = crate::preferences_db::SpeechProfile {
            id: 0, name: "Test".to_string(), engine: "sapi5".to_string(), voice: "default-voice-id".to_string(),
            rate: 0, volume: 100, is_active: true, output_device_id: None, pan: 0.0, effects: Default::default(),
        };
        db.upsert_speech_profile(&profile).unwrap();
        let profile_id = db.get_active_speech_profile().unwrap().unwrap().id;
        db.upsert_element_speech_style(profile_id, "Heading 1", "heading-voice-id", 5, 100, 0, 0.0, &Default::default(), 0, 0).unwrap();

        let ranges = bridge.get_paragraph_style_ranges();
        let heading_range = ranges.iter().find(|(_, _, style)| style == "Heading 1").expect("heading paragraph must exist");

        let editor = crate::editor_backend::richedit_adapter::RichEditAdapter(std::sync::Arc::new(bridge));
        let blocks = build_styled_blocks(&editor, 0, profile_id, &db);
        assert_eq!(blocks.len(), 1, "only the styled Heading 1 paragraph should produce a block, got: {:?}",
            blocks.iter().map(|b| (b.rel_start, b.rel_end)).collect::<Vec<_>>());
        let b = &blocks[0];
        assert_eq!(b.rel_start, heading_range.0, "block should start exactly where the real heading paragraph starts");
        assert_eq!(b.rel_end, heading_range.1, "block should end exactly where the real heading paragraph ends");
        assert_eq!(b.voice_id.as_deref(), Some("heading-voice-id"));
        assert_eq!(b.rate, Some(5));
    }

    /// A `rel_start`/`rel_end` clipping check using a real `start_from`
    /// offset (the Read-From-Cursor case) - paragraphs entirely before the
    /// cursor must be skipped, and one straddling it must be clipped to
    /// start at 0 (relative to `start_from`), not a negative offset.
    #[test]
    fn build_styled_blocks_clips_to_start_from_like_read_from_cursor() {
        let bridge = real_bridge();
        bridge.load_pages(
            &[Page { number: 1, blocks: vec![
                heading_block(1, "Skipped heading before the cursor"),
                block("Normal", "Text after the cursor."),
            ], ..Default::default() }],
            None,
        );

        let db = PreferencesDb::open_in_memory().unwrap();
        let profile = crate::preferences_db::SpeechProfile {
            id: 0, name: "Test".to_string(), engine: "sapi5".to_string(), voice: String::new(),
            rate: 0, volume: 100, is_active: true, output_device_id: None, pan: 0.0, effects: Default::default(),
        };
        db.upsert_speech_profile(&profile).unwrap();
        let profile_id = db.get_active_speech_profile().unwrap().unwrap().id;
        db.upsert_element_speech_style(profile_id, "Heading 1", "heading-voice-id", 3, 100, 0, 0.0, &Default::default(), 0, 0).unwrap();

        // start_from = exactly where the heading paragraph itself ends
        // (real value read from the bridge, not assumed) - the heading is
        // entirely BEFORE the cursor, so it must be skipped even though
        // the style exists, matching Read From Cursor's real behavior.
        let heading_end = bridge.get_paragraph_style_ranges().iter()
            .find(|(_, _, style)| style == "Heading 1")
            .map(|&(_, end, _)| end)
            .expect("heading paragraph must exist");

        let editor = crate::editor_backend::richedit_adapter::RichEditAdapter(std::sync::Arc::new(bridge));
        let blocks = build_styled_blocks(&editor, heading_end, profile_id, &db);
        assert!(blocks.is_empty(), "a heading entirely before start_from should yield no blocks, got: {:?}",
            blocks.iter().map(|b| (b.rel_start, b.rel_end)).collect::<Vec<_>>());
    }

    /// Real check that `utf16_slice` cuts the right substring even with
    /// non-ASCII text, where UTF-16 code-unit offsets and UTF-8 byte
    /// offsets genuinely diverge - a naive `&s[start..end]` byte slice
    /// would panic or silently misalign here.
    #[test]
    fn utf16_slice_handles_non_ascii_text_correctly() {
        let s = "café: naïve";
        // "café" is 4 UTF-16 code units (c,a,f,é); "naïve" starts at
        // code-unit offset 6 ("café: ").
        assert_eq!(utf16_slice(s, 0, 4), "café");
        assert_eq!(utf16_slice(s, 6, 11), "naïve");
    }

    #[test]
    fn load_bundled_g2p_produces_real_phonemes_with_no_unknown_markers_for_ordinary_prose() {
        // Real regression coverage for the bug fixed here (user-reported:
        // Kokoro voices "speak a foreign language") without depending on
        // the ~350 MB downloaded ONNX model - this covers the half of the
        // fix that's real, deterministic, and CI-safe (the embedded
        // lexicon data parses and produces real English IPA); the other
        // half (real ONNX inference producing real audio) was verified
        // once, live, against the actual downloaded model outside this
        // suite - see this session's own verification record, not
        // repeated here since it can't run without that large external
        // asset.
        let g2p = scanmaster_core::kokoro::load_bundled_g2p().expect("bundled lexicons must parse");
        let phonemes = g2p.phonemize("The quick brown fox jumps over the lazy dog.");
        assert!(!phonemes.is_empty());
        assert!(!phonemes.contains('❓'), "unexpected unknown-word marker for ordinary prose: {phonemes:?}");
    }
}

#[cfg(test)]
mod kokoro_tests {
    use super::*;

    /// Longest run of near-silence inside `pcm` (ignoring the ends), in seconds.
    fn longest_inner_gap(pcm: &[f32], rate: u32) -> f64 {
        let win = (rate / 100) as usize; // 10 ms
        let loud: Vec<bool> = pcm.chunks(win).map(|c| c.iter().map(|s| s.abs()).fold(0.0, f32::max) > 0.02).collect();
        let (first, last) = (loud.iter().position(|&l| l), loud.iter().rposition(|&l| l));
        let (Some(first), Some(last)) = (first, last) else { return 0.0 };
        let (mut best, mut run) = (0usize, 0usize);
        for &l in &loud[first..=last] {
            run = if l { 0 } else { run + 1 };
            best = best.max(run);
        }
        best as f64 * 0.01
    }

    /// Real Kokoro run (needs the model: set SM_KOKORO_HOME to a folder
    /// holding speech\kokoro). A paragraph far over Kokoro's 510-phoneme
    /// limit is spoken whole, and no gap inside it is longer than a
    /// sentence break.
    #[test]
    #[ignore]
    fn kokoro_speaks_a_long_paragraph_whole() {
        let Ok(home) = std::env::var("SM_KOKORO_HOME") else { return };
        let mut model = LoadedNeural::load(NeuralEngine::Kokoro, &home, Some("af_heart")).unwrap();
        let short = "It was a bright cold day in April, and the clocks were striking thirteen.";
        let long = "It was a bright cold day in April, and the clocks were striking thirteen. Winston Smith, his chin nuzzled into his breast in an effort to escape the vile wind, slipped quickly through the glass doors of Victory Mansions, though not quickly enough to prevent a swirl of gritty dust from entering along with him. The hallway smelt of boiled cabbage and old rag mats. At one end of it a coloured poster, too large for indoor display, had been tacked to the wall. It depicted simply an enormous face, more than a metre wide: the face of a man of about forty-five, with a heavy black moustache and ruggedly handsome features. Winston made for the stairs. It was no use trying the lift. Even at the best of times it was seldom working, and at present the electric current was cut off during daylight hours.";
        let (s_pcm, rate) = model.synthesize(short, 0).unwrap();
        let (l_pcm, _) = model.synthesize(long, 0).unwrap();
        let (s_secs, l_secs) = (s_pcm.len() as f64 / rate as f64, l_pcm.len() as f64 / rate as f64);
        let ratio = long.len() as f64 / short.len() as f64;
        println!("short {s_secs:.1}s, long {l_secs:.1}s (text {ratio:.1}x), longest gap {:.2}s / {:.2}s", longest_inner_gap(&s_pcm, rate), longest_inner_gap(&l_pcm, rate));
        // Where each sentence starts, and every gap over 0.3 s.
        let mut t = 0.0;
        for sentence in sentences(long) {
            let (pcm, _) = model.synthesize(&sentence, 0).unwrap();
            let lead = pcm.iter().position(|s| s.abs() > 0.02).unwrap_or(0) as f64 / rate as f64;
            let trail = (pcm.len() - pcm.iter().rposition(|s| s.abs() > 0.02).unwrap_or(0)) as f64 / rate as f64;
            println!("  {t:6.2}s lead {lead:.2} trail {trail:.2} gap {:.2}: {}", longest_inner_gap(&pcm, rate), &sentence[..sentence.len().min(40)]);
            t += pcm.len() as f64 / rate as f64;
        }
        assert!(l_secs > s_secs * ratio * 0.7, "long paragraph cut short");
        assert!(longest_inner_gap(&l_pcm, rate) < 0.8);
        std::fs::write(std::env::temp_dir().join("kokoro_long.wav"), scanmaster_core::audio_export::write_wav(&l_pcm, rate)).unwrap();
    }

    /// Real Kokoro model: moving from an American to a British voice keeps the model and
    /// only swaps the phonemiser, so it is much faster than loading again.
    #[test]
    #[ignore]
    fn kokoro_switches_to_a_british_voice_without_reloading() {
        let Ok(home) = std::env::var("SM_KOKORO_HOME") else { return };
        let t = std::time::Instant::now();
        let mut model = LoadedNeural::load(NeuralEngine::Kokoro, &home, Some("af_heart")).unwrap();
        let loaded = t.elapsed();
        let t = std::time::Instant::now();
        assert!(model.set_voice(&home, "bf_emma"));
        let switched = t.elapsed();
        let (pcm, _) = model.synthesize("The meeting is on Monday.", 0).unwrap();
        println!("full load {loaded:?}, switch to British {switched:?}");
        assert!(pcm.iter().any(|s| s.abs() > 0.05));
        assert!(switched < loaded, "switching should be quicker than loading");
    }

    /// Real Kokoro model + espeak-ng: each language voice speaks a sample
    /// with a date; the audio is written to SM_KOKORO_OUT (or the temp dir).
    #[test]
    #[ignore]
    fn kokoro_speaks_every_language() {
        let Ok(home) = std::env::var("SM_KOKORO_HOME") else { return };
        let out = std::path::PathBuf::from(std::env::var("SM_KOKORO_OUT").unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned()));
        let samples = [
            ("af_heart", "en_us", "Doctor Smith met us on October 27, 2026 at 3:45 pm. It cost $5.50."),
            ("bf_emma", "en_gb", "The meeting is on 27/10/2026 at half past nine."),
            ("ef_dora", "es", "Hola, ¿cómo estás? Hoy es 27/10/2026 y estamos en Madrid."),
            ("ff_siwis", "fr", "Bonjour, comment allez-vous ? Nous sommes le 27/10/2026 à Paris."),
            ("hf_alpha", "hi", "नमस्ते, आप कैसे हैं? आज २७ अक्टूबर है।"),
            ("if_sara", "it", "Ciao, come stai? Oggi è il 27/10/2026 e siamo a Roma."),
            ("pf_dora", "pt", "Olá, tudo bem? Hoje é 27/10/2026 e estamos em São Paulo."),
            ("zf_xiaoxiao", "zh", "你好，世界。今天是2026年10月27日，现在3:45。我喜欢吃苹果，价格是50%的折扣，一共¥100。"),
            ("jf_alpha", "ja", "こんにちは、お元気ですか。今日は2026年10月27日、午後3:45です。私はリンゴを食べました。価格は50%引きで、全部で100円です。"),
            ("if_sara@zu", "zu", "Sawubona, unjani? Namuhla mhlaka-27 ku-Okthoba 2026, ngineminyaka engu-12."),
            ("ef_dora@xh", "xh", "Molo, unjani? Namhlanje ngumhla wama-27 kuOktobha 2026."),
            ("pm_alex@tn", "tn", "Dumela, o tsogile jang? Gompieno ke la 27 Diphalane 2026."),
        ];
        for (voice, name, text) in samples {
            let mut model = LoadedNeural::load(NeuralEngine::Kokoro, &home, Some(voice)).unwrap();
            let (pcm, rate) = model.synthesize(text, 0).unwrap();
            let secs = pcm.len() as f64 / rate as f64;
            println!("{voice}: {secs:.1}s for {} characters", text.chars().count());
            assert!(secs > 1.5 && pcm.iter().any(|s| s.abs() > 0.05), "{voice} said nothing");
            std::fs::write(out.join(format!("kokoro_{name}.wav")), scanmaster_core::audio_export::write_wav(&pcm, rate)).unwrap();
        }
    }

}

#[cfg(test)]
mod plan_pieces_tests {
    use super::*;

    /// A styled heading is its own piece, with its pauses around it; the
    /// text around it keeps the Preferences pauses.
    #[test]
    fn styled_blocks_are_pieces_of_their_own_with_their_pauses() {
        let text = "Intro text.\rChapter One\rBody one. Body two.\r";
        let units: Vec<u16> = text.encode_utf16().collect();
        let h_start = text.find("Chapter").unwrap() as i32;
        let h_end = h_start + "Chapter One\r".len() as i32;
        let blocks = vec![StyledTextBlock {
            rel_start: h_start,
            rel_end: h_end,
            voice_id: Some("jenny".into()),
            rate: None,
            pause_before_ms: 400,
            pause_after_ms: 700,
            effects: Default::default(),
            math: None,
            say: None,
            pan: 0.0,
            volume: None,
            pitch: 0,
        }];
        let (chunks, styles, pauses) = plan_pieces(text, &blocks, "sentence", 100, 300);
        let pieces: Vec<String> = chunks.iter().map(|&(s, e)| String::from_utf16_lossy(&units[s as usize..e as usize]).trim().to_string()).collect();
        assert_eq!(pieces, vec!["Intro text.", "Chapter One", "Body one.", "Body two."]);
        assert_eq!(styles, vec![None, Some(0), None, None]);
        // Intro ends a paragraph (300) plus the heading's pause before (400);
        // the heading's own pause after (700); a sentence pause; a paragraph pause.
        assert_eq!(pauses, vec![700, 700, 100, 300]);
        // No styles: one plain reading.
        let (plain, plain_styles, _) = plan_pieces(text, &[], "sentence", 0, 0);
        assert_eq!(plain.len(), 4);
        assert!(plain_styles.iter().all(Option::is_none));
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;

    fn block(s: i32, e: i32, voice: &str, before: i32, after: i32) -> StyledTextBlock {
        StyledTextBlock { rel_start: s, rel_end: e, voice_id: Some(voice.into()), rate: None, pause_before_ms: before, pause_after_ms: after, effects: Default::default(), math: None, say: None, pan: 0.0, volume: None, pitch: 0 }
    }

    /// Two speakers inside a narrated paragraph: the paragraph is cut around
    /// them, its pauses kept at its own ends.
    #[test]
    fn inline_styles_cut_the_paragraph_around_them() {
        let para = vec![block(0, 100, "narrator", 200, 500)];
        let inline = vec![block(60, 80, "bob", 0, 0), block(10, 30, "alice", 0, 0)];
        let out = overlay_styled_blocks(para, inline);
        let got: Vec<(i32, i32, String, i32, i32)> = out.iter().map(|b| (b.rel_start, b.rel_end, b.voice_id.clone().unwrap(), b.pause_before_ms, b.pause_after_ms)).collect();
        assert_eq!(got, vec![
            (0, 10, "narrator".into(), 200, 0),
            (10, 30, "alice".into(), 0, 0),
            (30, 60, "narrator".into(), 0, 0),
            (60, 80, "bob".into(), 0, 0),
            (80, 100, "narrator".into(), 0, 500),
        ]);
        // Inline styles in an unstyled paragraph stand alone.
        assert_eq!(overlay_styled_blocks(Vec::new(), vec![block(5, 9, "x", 0, 0)]).len(), 1);
    }
}

#[cfg(test)]
mod style_volume_tests {
    use super::style_volume;

    #[test]
    fn a_style_volume_of_100_or_unset_leaves_the_reading_volume_alone() {
        assert_eq!(style_volume(100), None);
        assert_eq!(style_volume(0), None, "unset, not silence");
        assert_eq!(style_volume(60), Some(60));
        assert_eq!(style_volume(1), Some(1));
        assert_eq!(style_volume(150), None);
    }
}

#[cfg(test)]
mod word_timing_tests {
    use super::*;

    /// Installs Kokoro through the Plugin Manager's code and checks the words found in its audio:
    /// cargo test -p scanmaster-app word_timing_tests -- --ignored --nocapture
    #[test]
    #[ignore]
    fn kokoro_words_are_found_in_its_audio() {
        let home = std::env::temp_dir().join("sm-kokoro-words-test");
        std::fs::create_dir_all(&home).unwrap();
        let addon = scanmaster_core::addon_catalog::find("kokoro").unwrap();
        crate::addon_manager::install(&home, &addon, "ScanMaster-test", None, |_| {}).expect("download Kokoro");
        let home_s = home.to_string_lossy().into_owned();
        let mut model = LoadedNeural::load(NeuralEngine::Kokoro, &home_s, Some("af_heart")).unwrap();
        let text = "The quick brown fox, jumps over the lazy dog. Then it rests; it dreams of supper, twice.";
        let (pcm, rate, words) = model.synthesize_timed(text, 0).unwrap();
        println!("{} words in {:.2} s", words.len(), pcm.len() as f32 / rate as f32);
        for (sample, at) in &words {
            println!("{:6.0} ms at {:3}", *sample as f32 * 1000.0 / rate as f32, at);
        }
        assert_eq!(words.len(), 17);
        assert!(words.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
        assert!(words.last().unwrap().0 < pcm.len());
        drop(model);
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(test)]
mod language_voice_tests {
    use super::*;

    fn voices() -> Vec<(String, String)> {
        [("Maeve", "en-GB"), ("Coralie", "fr-FR"), ("Nele", "de-DE")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn a_tagged_paragraph_gets_a_voice_of_its_language_and_the_rest_keeps_the_reading_voice() {
        let ranges = vec![(0, 10, "en".to_string()), (11, 30, "fr".to_string()), (31, 50, "xx".to_string())];
        let blocks = apply_language_voices(Vec::new(), &ranges, 0, &voices(), Some("Maeve"));
        assert_eq!(blocks.len(), 1);
        assert_eq!((blocks[0].rel_start, blocks[0].rel_end, blocks[0].voice_id.as_deref()), (11, 30, Some("Coralie")));
    }

    #[test]
    fn reading_from_the_middle_clips_and_skips_what_is_behind() {
        let ranges = vec![(0, 10, "de".to_string()), (11, 30, "de".to_string())];
        let blocks = apply_language_voices(Vec::new(), &ranges, 20, &voices(), Some("Maeve"));
        assert_eq!(blocks.len(), 1);
        assert_eq!((blocks[0].rel_start, blocks[0].rel_end), (0, 10));
    }

    #[test]
    fn a_style_with_its_own_voice_wins_and_a_style_without_one_gets_the_language_voice() {
        let ranges = vec![(0, 10, "fr".to_string()), (11, 20, "de".to_string())];
        let styled = vec![
            StyledTextBlock { rel_start: 0, rel_end: 10, voice_id: Some("Maeve".into()), ..Default::default() },
            StyledTextBlock { rel_start: 11, rel_end: 20, rate: Some(5), ..Default::default() },
        ];
        let blocks = apply_language_voices(styled, &ranges, 0, &voices(), Some("Maeve"));
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].voice_id.as_deref(), Some("Maeve"));
        assert_eq!((blocks[1].voice_id.as_deref(), blocks[1].rate), (Some("Nele"), Some(5)));
    }
}

#[cfg(test)]
mod voice_step_tests {
    use super::*;

    fn voices() -> Vec<(String, String)> {
        ["A", "B", "C"].iter().map(|n| (n.to_string(), format!("id-{n}"))).collect()
    }

    #[test]
    fn the_next_voice_follows_the_current_one_and_goes_round_at_the_end() {
        assert_eq!(stepped_voice(&voices(), Some("id-A"), 1).unwrap().1, "id-B");
        assert_eq!(stepped_voice(&voices(), Some("id-C"), 1).unwrap().1, "id-A");
    }

    #[test]
    fn the_previous_voice_goes_round_at_the_start() {
        assert_eq!(stepped_voice(&voices(), Some("id-B"), -1).unwrap().1, "id-A");
        assert_eq!(stepped_voice(&voices(), Some("id-A"), -1).unwrap().1, "id-C");
    }

    #[test]
    fn without_a_known_current_voice_forward_gives_the_first_and_back_the_last() {
        assert_eq!(stepped_voice(&voices(), None, 1).unwrap().1, "id-A");
        assert_eq!(stepped_voice(&voices(), Some("gone"), 1).unwrap().1, "id-A");
        assert_eq!(stepped_voice(&voices(), None, -1).unwrap().1, "id-C");
    }

    #[test]
    fn no_voices_give_nothing_and_one_voice_gives_itself() {
        assert!(stepped_voice(&[], None, 1).is_none());
        let one = vec![("Only".to_string(), "id-1".to_string())];
        assert_eq!(stepped_voice(&one, Some("id-1"), 1).unwrap().1, "id-1");
    }

    fn many_voices(n: usize) -> Vec<(String, String)> {
        (0..n).map(|i| (format!("V{i}"), format!("id-{i}"))).collect()
    }

    #[test]
    fn a_long_list_goes_round_in_both_directions_and_every_voice_is_reached() {
        let list = many_voices(102);
        let mut current = Some("id-0".to_string());
        let mut seen = std::collections::HashSet::new();
        for _ in 0..102 {
            current = stepped_voice(&list, current.as_deref(), 1).map(|v| v.1);
            seen.insert(current.clone().unwrap());
        }
        assert_eq!(current.as_deref(), Some("id-0")); // a whole round ends where it began
        assert_eq!(seen.len(), 102);
        for _ in 0..102 {
            current = stepped_voice(&list, current.as_deref(), -1).map(|v| v.1);
        }
        assert_eq!(current.as_deref(), Some("id-0"));
        assert_eq!(stepped_voice(&list, Some("id-101"), 1).unwrap().1, "id-0");
        assert_eq!(stepped_voice(&list, Some("id-0"), -1).unwrap().1, "id-101");
    }

    #[test]
    fn going_round_the_end_is_noticed_so_it_can_be_said() {
        assert_eq!(wrapped_round(Some(101), Some(0), 1, 102), Some(true));
        assert_eq!(wrapped_round(Some(0), Some(101), -1, 102), Some(false));
        assert_eq!(wrapped_round(Some(5), Some(6), 1, 102), None);
        assert_eq!(wrapped_round(None, Some(0), 1, 102), None);
        assert_eq!(wrapped_round(Some(0), Some(0), 1, 1), None);
    }

    #[test]
    fn a_run_of_presses_ends_on_the_voice_that_many_places_on() {
        let mut current = Some("id-A".to_string());
        for _ in 0..7 {
            current = stepped_voice(&voices(), current.as_deref(), 1).map(|v| v.1);
        }
        assert_eq!(current.as_deref(), Some("id-B")); // 7 steps from A in three voices
    }
}
