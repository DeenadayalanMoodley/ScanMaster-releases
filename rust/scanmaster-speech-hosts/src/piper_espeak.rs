//! Text -> per-sentence phoneme lists via `libespeak-ng.dll`, Rust port of
//! `legacy/ScanMaster.Core/Speech/Piper/PiperEspeakNg.cs` +
//! `PiperPhonemizer.cs`. Uses `libloading` (already established for the
//! Phase 0 DTWAIN spike) instead of .NET's `[DllImport]` +
//! `NativeLibrary.SetDllImportResolver`, calling
//! `espeak_TextToPhonemes` (not the newer
//! `espeak_TextToPhonemesWithTerminator`, which the stock espeak-ng 1.52.0
//! Windows DLL genuinely does not export - confirmed the same way the C#
//! original confirmed it, real end-to-end symbol resolution against the
//! actual DLL rather than assumed from upstream headers).
//!
//! **The single-dedicated-thread design is carried forward deliberately,
//! not simplified away**: the C# original's own comment documents a real
//! production bug (STATUS_STACK_BUFFER_OVERRUN / access violations)
//! traced to espeak-ng's internal TLS-like state being touched from
//! different OS threads across separate calls - a lock alone prevents
//! *overlapping* calls but not calls from *different threads*, which is
//! what some native libraries with thread-local state actually need ruled
//! out. `EspeakWorker` reproduces the same fix: one persistent background
//! thread, a channel of boxed closures run strictly in submission order,
//! for the whole process lifetime.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::OnceLock;

use libloading::{Library, Symbol};

pub const CHARS_UTF8: c_int = 1;
pub const PHONEMES_IPA: c_int = 0x02;
const AUDIO_OUTPUT_SYNCHRONOUS: c_int = 2;

type EspeakInitializeFn =
    unsafe extern "C" fn(output: c_int, buffer_length: c_int, path: *const c_char, options: c_int) -> c_int;
type EspeakSetVoiceByNameFn = unsafe extern "C" fn(name: *const c_char) -> c_int;
type EspeakTextToPhonemesFn =
    unsafe extern "C" fn(textptr: *mut *const c_void, textmode: c_int, phonememode: c_int) -> *const c_char;
type EspeakTerminateFn = unsafe extern "C" fn() -> c_int;

/// Real dynamically-loaded espeak-ng function table - kept alive for the
/// process lifetime (leaked, deliberately: espeak-ng is never unloaded
/// once initialized, same lifetime as the C# original's static
/// `[DllImport]` bindings).
struct EspeakLib {
    _lib: Library,
    initialize: EspeakInitializeFn,
    set_voice_by_name: EspeakSetVoiceByNameFn,
    text_to_phonemes: EspeakTextToPhonemesFn,
    #[allow(dead_code)]
    terminate: EspeakTerminateFn,
}

impl EspeakLib {
    unsafe fn load(dll_path: &Path) -> Result<Self, String> {
        let lib = Library::new(dll_path).map_err(|e| format!("failed to load {}: {e}", dll_path.display()))?;
        let initialize: Symbol<EspeakInitializeFn> = lib
            .get(b"espeak_Initialize")
            .map_err(|e| format!("espeak_Initialize not found: {e}"))?;
        let set_voice_by_name: Symbol<EspeakSetVoiceByNameFn> = lib
            .get(b"espeak_SetVoiceByName")
            .map_err(|e| format!("espeak_SetVoiceByName not found: {e}"))?;
        let text_to_phonemes: Symbol<EspeakTextToPhonemesFn> = lib
            .get(b"espeak_TextToPhonemes")
            .map_err(|e| format!("espeak_TextToPhonemes not found: {e}"))?;
        let terminate: Symbol<EspeakTerminateFn> = lib
            .get(b"espeak_Terminate")
            .map_err(|e| format!("espeak_Terminate not found: {e}"))?;

        // Detach raw fn pointers from the `Symbol` borrow so they can
        // outlive this function - safe as long as `_lib` (below) outlives
        // every call through them, which it does: both fields live in the
        // same struct with `_lib` declared first (drop order follows
        // declaration order in Rust, so `_lib` drops last).
        let initialize = *initialize;
        let set_voice_by_name = *set_voice_by_name;
        let text_to_phonemes = *text_to_phonemes;
        let terminate = *terminate;

        Ok(Self { _lib: lib, initialize, set_voice_by_name, text_to_phonemes, terminate })
    }
}

/// One persistent background thread that every espeak-ng call is
/// marshalled onto - direct port of the C# `EspeakThread` inner class.
struct EspeakWorker {
    tx: SyncSender<Box<dyn FnOnce() + Send>>,
}

static WORKER: OnceLock<EspeakWorker> = OnceLock::new();

impl EspeakWorker {
    fn get() -> &'static EspeakWorker {
        WORKER.get_or_init(|| {
            let (tx, rx) = sync_channel::<Box<dyn FnOnce() + Send>>(0);
            std::thread::Builder::new()
                .name("PiperEspeakNg".to_string())
                .spawn(move || {
                    for job in rx {
                        job();
                    }
                })
                .expect("failed to start the dedicated espeak-ng worker thread");
            EspeakWorker { tx }
        })
    }

    /// Runs `work` on the dedicated espeak-ng thread and blocks until it
    /// completes, returning its result - mirrors `EspeakThread.Invoke<T>`.
    fn invoke<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> T {
        let (result_tx, result_rx) = sync_channel(1);
        self.tx
            .send(Box::new(move || {
                let _ = result_tx.send(work());
            }))
            .expect("espeak-ng worker thread has exited unexpectedly");
        result_rx.recv().expect("espeak-ng worker thread dropped the result channel")
    }
}

// Only ever touched from the dedicated worker thread, enforced by routing
// every access through `EspeakWorker::invoke` - real thread-affinity, not
// just a comment's promise, since nothing outside this module can reach
// `LIB` directly.
static LIB: OnceLock<Result<EspeakLib, String>> = OnceLock::new();

fn ensure_initialized(dll_path: &Path, data_root: &Path) -> Result<(), String> {
    let lib_result = LIB.get_or_init(|| unsafe { EspeakLib::load(dll_path) });
    let lib = lib_result.as_ref().map_err(|e| e.clone())?;

    static INITIALIZED: OnceLock<Result<(), String>> = OnceLock::new();
    INITIALIZED
        .get_or_init(|| {
            let data_root_c = CString::new(data_root.to_string_lossy().as_ref())
                .map_err(|e| format!("invalid espeak-ng data path: {e}"))?;
            let rate = unsafe { (lib.initialize)(AUDIO_OUTPUT_SYNCHRONOUS, 0, data_root_c.as_ptr(), 0) };
            if rate < 0 {
                return Err(
                    "Failed to initialize espeak-ng (libespeak-ng.dll or espeak-ng-data is missing or corrupt)."
                        .to_string(),
                );
            }
            Ok(())
        })
        .clone()
}

/// Text -> phonemes, one list of individual (NFD-decomposed) codepoint
/// strings per sentence - matches `PiperPhonemizer.Phonemize`'s return
/// shape. Safe to call from any thread; the real work always runs on the
/// dedicated espeak-ng worker thread.
pub fn phonemize(
    dll_path: &Path,
    data_root: &Path,
    espeak_voice: &str,
    text: &str,
) -> Result<Vec<Vec<String>>, String> {
    let dll_path = dll_path.to_path_buf();
    let data_root = data_root.to_path_buf();
    let espeak_voice = espeak_voice.to_string();
    let text = text.to_string();

    EspeakWorker::get().invoke(move || phonemize_on_espeak_thread(&dll_path, &data_root, &espeak_voice, &text))
}

fn phonemize_on_espeak_thread(
    dll_path: &Path,
    data_root: &Path,
    espeak_voice: &str,
    text: &str,
) -> Result<Vec<Vec<String>>, String> {
    ensure_initialized(dll_path, data_root)?;
    let lib = LIB.get().unwrap().as_ref().map_err(|e| e.clone())?;

    let voice_c = CString::new(espeak_voice).map_err(|e| format!("invalid voice name: {e}"))?;
    if unsafe { (lib.set_voice_by_name)(voice_c.as_ptr()) } != 0 {
        return Err(format!("espeak-ng: unknown voice '{espeak_voice}'"));
    }

    let mut sentences: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();

    // A NUL-terminated UTF-8 buffer espeak-ng reads from and advances a
    // cursor through - the same `Marshal.AllocHGlobal`+cursor-walking
    // approach the C# original uses, since `espeak_TextToPhonemes` takes
    // `const void **` and mutates the caller's cursor in place.
    let mut buffer: Vec<u8> = text.as_bytes().to_vec();
    buffer.push(0);
    let buffer_start = buffer.as_ptr() as usize;
    let buffer_end = buffer_start + buffer.len(); // points at the terminating NUL
    let mut cursor: *const c_void = buffer.as_ptr() as *const c_void;

    while !cursor.is_null() {
        let result_ptr = unsafe { (lib.text_to_phonemes)(&mut cursor, CHARS_UTF8, PHONEMES_IPA) };
        let mut phoneme_str = if result_ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(result_ptr) }.to_string_lossy().into_owned()
        };
        phoneme_str = strip_lang_switches(&phoneme_str);

        let scan_end = if cursor.is_null() { buffer_end } else { cursor as usize };
        let mut offset = scan_end as isize - buffer_start as isize - 1;
        let mut terminator_char = '\0';
        while offset >= 0 {
            let b = buffer[offset as usize];
            if b == 0 {
                offset -= 1;
                continue;
            }
            let c = b as char;
            if c.is_whitespace() {
                offset -= 1;
                continue;
            }
            terminator_char = c;
            break;
        }

        let terminator_str = match terminator_char {
            '.' => ".",
            '!' => "!",
            '?' => "?",
            ',' => ",",
            ':' => ":",
            ';' => ";",
            _ => "",
        };
        let end_of_sentence = matches!(terminator_str, "." | "!" | "?") || cursor.is_null();

        phoneme_str.push_str(terminator_str);
        if matches!(terminator_str, "," | ":" | ";") {
            phoneme_str.push(' ');
        }

        for c in unicode_normalization::UnicodeNormalization::nfd(phoneme_str.as_str()) {
            current.push(c.to_string());
        }

        if end_of_sentence {
            sentences.push(std::mem::take(&mut current));
        }
    }

    if !current.is_empty() {
        sentences.push(current);
    }

    Ok(sentences)
}

/// IPA for `text` as one string, with `^` between the halves of diphthongs and affricates and
/// clauses joined by a space - the form Kokoro's phoneme tables expect. Safe to call from any thread.
pub fn ipa_with_ties(dll_path: &Path, data_root: &Path, espeak_voice: &str, text: &str) -> Result<String, String> {
    let dll_path = dll_path.to_path_buf();
    let data_root = data_root.to_path_buf();
    let espeak_voice = espeak_voice.to_string();
    let text = text.to_string();
    EspeakWorker::get().invoke(move || {
        ensure_initialized(&dll_path, &data_root)?;
        let lib = LIB.get().unwrap().as_ref().map_err(|e| e.clone())?;
        let voice_c = CString::new(espeak_voice.as_str()).map_err(|e| format!("invalid voice name: {e}"))?;
        if unsafe { (lib.set_voice_by_name)(voice_c.as_ptr()) } != 0 {
            return Err(format!("espeak-ng: unknown voice '{espeak_voice}'"));
        }
        // IPA, with the tie character '^' (bit 7 and the character in bits 8-23).
        let mode = PHONEMES_IPA | 0x80 | ((b'^' as c_int) << 8);
        let mut buffer: Vec<u8> = text.as_bytes().to_vec();
        buffer.push(0);
        let mut cursor: *const c_void = buffer.as_ptr() as *const c_void;
        let mut clauses: Vec<String> = Vec::new();
        while !cursor.is_null() {
            let result = unsafe { (lib.text_to_phonemes)(&mut cursor, CHARS_UTF8, mode) };
            if !result.is_null() {
                let clause = strip_lang_switches(&unsafe { CStr::from_ptr(result) }.to_string_lossy());
                if !clause.trim().is_empty() {
                    clauses.push(clause.trim().to_string());
                }
            }
        }
        Ok(clauses.join(" "))
    })
}

/// Strips espeak-ng's `(lang)` inline language-switch markers - direct
/// port of `PiperPhonemizer`'s `LangSwitchPattern` regex, done with plain
/// string scanning instead of pulling in a regex dependency for one simple
/// balanced-paren strip (`scanmaster-core` already carries a real `regex`
/// dependency for import/export, but this module deliberately stays
/// dependency-minimal - it isn't shared with that crate).
fn strip_lang_switches(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_parens = false;
    for c in s.chars() {
        match c {
            '(' => in_parens = true,
            ')' => in_parens = false,
            _ if !in_parens => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_lang_switches_removes_parenthesized_segments_only() {
        assert_eq!(strip_lang_switches("h @0 l (en)o(fr)U"), "h @0 l oU");
        assert_eq!(strip_lang_switches("plain text"), "plain text");
    }
}
