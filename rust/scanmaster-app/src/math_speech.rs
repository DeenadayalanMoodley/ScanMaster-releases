//! Equations spoken by MathCAT (DAISY's math speech and braille library,
//! the engine behind NVDA's MathCAT add-on), built in with its rules.
//!
//! MathCAT keeps its state per thread, so every call runs on one worker
//! thread of its own, started on first use; any thread may call these.
//! Preferences > Speech settings `prefs.math_speech_style` (ClearSpeak or
//! SimpleSpeak or MathSpeak) and `prefs.math_verbosity` (Terse, Medium,
//! Verbose) are applied on each call.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

/// MathCAT keeps one equation at a time, so tests that read or explore one take turns.
#[cfg(test)]
static TEST_LOCK: Mutex<()> = Mutex::new(());

type Job = Box<dyn FnOnce() + Send>;

static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

/// Runs `f` on the MathCAT thread and waits for its answer.
fn on_worker<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let sender = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("mathcat".into())
            .spawn(move || {
                for job in rx {
                    job();
                }
            })
            .expect("start the MathCAT thread");
        Mutex::new(tx)
    });
    let (tx, rx) = channel();
    let job: Job = Box::new(move || {
        let _ = tx.send(f());
    });
    sender.lock().ok()?.send(job).ok()?;
    rx.recv().ok()
}

thread_local! {
    /// Whether the rules are loaded on this (the MathCAT) thread, and the
    /// preferences last set.
    static READY: std::cell::RefCell<Option<Result<(), String>>> = const { std::cell::RefCell::new(None) };
    static PREFS: std::cell::RefCell<(String, String, String)> = const { std::cell::RefCell::new((String::new(), String::new(), String::new())) };
}

fn init() -> Result<(), String> {
    READY.with(|r| {
        if let Some(done) = r.borrow().as_ref() {
            return done.clone();
        }
        let result = (|| {
            libmathcat::interface::set_rules_dir("Rules").map_err(|e| libmathcat::errors_to_string(&e))?;
            for (name, value) in [
                ("Language", "en"),
                ("TTS", "None"),
                ("Impairment", "Blindness"),
                ("DecimalSeparator", "Auto"),
                ("BrailleCode", "Nemeth"),
                ("Bookmark", "false"),
            ] {
                libmathcat::interface::set_preference(name, value).map_err(|e| libmathcat::errors_to_string(&e))?;
            }
            Ok(())
        })();
        if let Err(e) = &result {
            scanmaster_core::logging::log_error("Math", &format!("MathCAT could not start: {e}"));
        }
        *r.borrow_mut() = Some(result.clone());
        result
    })
}

/// The speech style, verbosity and braille code from Preferences > Speech.
fn wanted_prefs() -> (String, String, String) {
    let db = crate::preferences_db_for_dialogs();
    let get = |key: &str, default: &str| {
        db.as_ref().and_then(|d| d.get_setting(key)).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string())
    };
    (get("prefs.math_speech_style", "ClearSpeak"), get("prefs.math_verbosity", "Medium"), get("prefs.math_braille_code", "Nemeth"))
}

fn apply_prefs(prefs: &(String, String, String)) -> Result<(), String> {
    PREFS.with(|p| {
        let mut p = p.borrow_mut();
        if *p != *prefs {
            let set = |name: &str, value: &str| libmathcat::interface::set_preference(name, value).map_err(|e| libmathcat::errors_to_string(&e));
            set("SpeechStyle", &prefs.0)?;
            set("Verbosity", &prefs.1)?;
            set("BrailleCode", &prefs.2)?;
            *p = prefs.clone();
        }
        Ok(())
    })
}

/// How `mathml` is spoken ("x equals the fraction with numerator ...").
pub(crate) fn speak(mathml: &str) -> Result<String, String> {
    // A test that explores an equation holds this for its whole walk; any other equation read waits.
    #[cfg(test)]
    let _one_at_a_time = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prefs = wanted_prefs();
    let mathml = mathml.to_string();
    on_worker(move || -> Result<String, String> {
        init()?;
        apply_prefs(&prefs)?;
        libmathcat::interface::set_mathml(&mathml).map_err(|e| libmathcat::errors_to_string(&e))?;
        let text = libmathcat::interface::get_spoken_text().map_err(|e| libmathcat::errors_to_string(&e))?;
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    })
    .unwrap_or_else(|| Err("the MathCAT thread stopped".into()))
}

/// `speak`, falling back to `fallback` (the equation's readable text) when
/// MathCAT can't read it - logged, so reading never stops on an equation.
pub(crate) fn speak_or(mathml: &str, fallback: &str) -> String {
    match speak(mathml) {
        Ok(t) if !t.trim().is_empty() => t,
        Ok(_) => fallback.to_string(),
        Err(e) => {
            scanmaster_core::logging::log_warn("Math", &format!("MathCAT could not read an equation: {e}"));
            fallback.to_string()
        }
    }
}

/// How `mathml` is spoken and its braille, in one go (for exploring an equation part by part).
pub(crate) fn speak_and_braille(mathml: &str) -> Result<(String, String), String> {
    #[cfg(test)]
    let _one_at_a_time = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prefs = wanted_prefs();
    let mathml = mathml.to_string();
    on_worker(move || -> Result<(String, String), String> {
        init()?;
        apply_prefs(&prefs)?;
        let err = |e: libmathcat::errors::Error| libmathcat::errors_to_string(&e);
        libmathcat::interface::set_mathml(&mathml).map_err(err)?;
        let text = libmathcat::interface::get_spoken_text().map_err(err)?;
        let braille = libmathcat::interface::get_braille("").unwrap_or_default();
        Ok((text.split_whitespace().collect::<Vec<_>>().join(" "), braille))
    })
    .unwrap_or_else(|| Err("the MathCAT thread stopped".into()))
}

/// The navigation mode to start in, from Preferences > Speech > Mathematics: Enhanced (the parts of
/// the mathematics), Simple (words) or Character (letters and digits).
fn wanted_nav_mode() -> String {
    let db = crate::preferences_db_for_dialogs();
    db.and_then(|d| d.get_setting("prefs.math_nav_mode"))
        .filter(|m| matches!(m.as_str(), "Enhanced" | "Simple" | "Character"))
        .unwrap_or_else(|| "Enhanced".to_string())
}

/// Starts exploring `mathml` the way NVDA's MathCAT add-on and JAWS's Math Viewer do: MathCAT's own
/// navigation, starting zoomed in one level (the first part of the equation). Returns what to say and
/// the braille of where it is. Left and Right then move between the parts at that level, Down zooms
/// into a part and Up out, Shift+Up and Shift+Down change the mode, Space reads, Enter says where you
/// are, Home and End go to the start and end, Backspace goes back; the keys go to MathCAT as they are.
pub(crate) fn explore_start(mathml: &str) -> Result<(String, String), String> {
    let prefs = wanted_prefs();
    let mode = wanted_nav_mode();
    let mathml = mathml.to_string();
    on_worker(move || -> Result<(String, String), String> {
        init()?;
        apply_prefs(&prefs)?;
        let err = |e: libmathcat::errors::Error| libmathcat::errors_to_string(&e);
        libmathcat::interface::set_mathml(&mathml).map_err(err)?;
        let whole = libmathcat::interface::get_spoken_text().map_err(err)?;
        libmathcat::interface::set_preference("NavMode", &mode).map_err(err)?;
        // Zoomed in one level, as the add-on does when it takes over (DoNavigateCommand("ZoomIn")).
        let first = libmathcat::interface::do_navigate_keypress(0x28, false, false, false, false).unwrap_or(whole);
        let braille = libmathcat::interface::get_navigation_braille().unwrap_or_default();
        Ok((first, braille))
    })
    .unwrap_or_else(|| Err("the MathCAT thread stopped".into()))
}

/// A key pressed while exploring (Windows virtual-key code; MathCAT uses the same codes): what to say,
/// and the braille of where it now is. A key MathCAT has no use for says nothing.
pub(crate) fn explore_key(vk: u16, shift: bool, ctrl: bool, alt: bool) -> Result<(String, String), String> {
    on_worker(move || -> Result<(String, String), String> {
        let spoken = match libmathcat::interface::do_navigate_keypress(vk as usize, shift, ctrl, alt, false) {
            Ok(s) => s,
            Err(e) => {
                let text = libmathcat::errors_to_string(&e);
                if text.contains("Unknown key press") || text.contains("Invalid argument to key_press") {
                    return Ok((String::new(), String::new()));
                }
                return Err(text);
            }
        };
        let braille = libmathcat::interface::get_navigation_braille().unwrap_or_default();
        Ok((spoken, braille))
    })
    .unwrap_or_else(|| Err("the MathCAT thread stopped".into()))
}

thread_local! {
    /// The MathML of the equation the caret was last on (UI thread).
    static LAST_AT_CARET: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// When the caret has just moved onto an equation ("Equation", then how MathCAT speaks it) or off
/// it ("Out of equation"), as a screen reader says on entering and leaving a math object.
pub(crate) fn entered_equation(editor: &dyn crate::editor_backend::EditorBackend) -> Option<String> {
    let sel = editor.selection();
    let now = if sel.start == sel.end { editor.math_at(sel.start) } else { None };
    let (changed, was) = LAST_AT_CARET.with(|c| {
        let mut last = c.borrow_mut();
        let changed = *last != now;
        let was = last.is_some();
        *last = now.clone();
        (changed, was)
    });
    if !changed {
        return None;
    }
    let left = if was { "Out of equation" } else { "" };
    let Some(mathml) = now else { return Some(left.to_string()) };
    let text = editor.math_ranges().into_iter().find(|&(s, e)| s <= sel.start && sel.start < e).map(|(start, end)| editor.text_range(crate::editor_backend::SelectionRange { start, end })).unwrap_or_default();
    let spoken = format!("Equation. {}", speak_or(&mathml, &text));
    Some(if left.is_empty() { spoken } else { format!("{left}. {spoken}") })
}

#[cfg(test)]
mod tests {
    #[test]
    fn speaks_quadratic_formula() {
        let mathml = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>x</mi><mo>=</mo><mfrac><mrow><mo>\u{2212}</mo><mi>b</mi><mo>\u{00B1}</mo><msqrt><mrow><msup><mi>b</mi><mn>2</mn></msup><mo>\u{2212}</mo><mn>4</mn><mi>a</mi><mi>c</mi></mrow></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow></math>";
        let spoken = super::speak(mathml).expect("MathCAT speaks");
        assert!(spoken.contains("square root") && spoken.contains("b squared"), "{spoken}");
        // Bad MathML is an error, not a crash.
        assert!(super::speak("<math><mfrac>").is_err());
        assert_eq!(super::speak_or("<math><mfrac>", "x"), "x");
    }
}

#[cfg(test)]
mod word_tests {
    /// An equation from Word, as imported, read by MathCAT.
    #[test]
    fn speaks_imported_word_equations() {
        let r = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
        for omml in [
            format!("{}<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", r("E=m"), r("c"), r("2")),
            format!(
                "<m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>{}<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
                r("i=1"), r("n"), r("i"), r("="), r("n(n+1)"), r("2")
            ),
        ] {
            let xml = format!("<m:oMath xmlns:m=\"m\">{omml}</m:oMath>");
            let mathml = scanmaster_core::math::omml_to_mathml(&scanmaster_core::xmltree::parse(xml.as_bytes()).unwrap());
            let spoken = super::speak(&mathml).expect("MathCAT reads it");
            eprintln!("{} -> {spoken}", scanmaster_core::math::mathml_to_linear(&mathml).unwrap());
            assert!(!spoken.is_empty());
        }
    }
}

#[cfg(test)]
mod explore_tests {
    const QUADRATIC: &str = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>x</mi><mo>=</mo><mfrac><mrow><mo>\u{2212}</mo><mi>b</mi><mo>\u{00B1}</mo><msqrt><mrow><msup><mi>b</mi><mn>2</mn></msup><mo>\u{2212}</mo><mn>4</mn><mi>a</mi><mi>c</mi></mrow></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow></math>";

    /// MathCAT's navigation, as NVDA's add-on uses it: it starts one level in, and the keys go to MathCAT
    /// as they are (a key MathCAT has no use for says nothing).
    #[test]
    fn exploring_uses_mathcats_navigation_like_nvda() {
        let _one_at_a_time = super::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (first, braille) = super::explore_start(QUADRATIC).expect("explore starts");
        assert!(!first.trim().is_empty() && !braille.is_empty(), "{first}");
        for vk in [0x27u16, 0x27, 0x28, 0x26, 0x25, 0x24, 0x23, 0x20, 0x0D, 0x08] {
            super::explore_key(vk, false, false, false).expect("a navigation key works");
        }
        // Shift+Down is the mode change; a letter is no navigation key and says nothing.
        super::explore_key(0x28, true, false, false).expect("the mode changes");
        assert_eq!(super::explore_key(0x41, false, false, false).unwrap().0, "");
    }
}
