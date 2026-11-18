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

/// One part of an equation, for the Explore Equation window: how it is spoken, its braille, and the parts
/// inside it (a fraction has its numerator and denominator, a root its radicand, a sum its terms).
#[derive(Debug, Clone, Default)]
pub(crate) struct ExploreNode {
    /// The part's place in what holds it, where that means something: "Numerator", "Exponent", "Radicand".
    pub role: Option<&'static str>,
    pub spoken: String,
    pub braille: String,
    pub children: Vec<ExploreNode>,
}

impl ExploreNode {
    /// What the Explore Equation window shows (and a screen reader says) for this part.
    pub(crate) fn label(&self) -> String {
        match self.role {
            Some(role) => format!("{role}: {}", self.spoken),
            None => self.spoken.clone(),
        }
    }
}

/// What the `index`th part of an element called `parent` is, if that means something.
fn role_in(parent: &str, index: usize) -> Option<&'static str> {
    match (parent, index) {
        ("mfrac", 0) => Some("Numerator"),
        ("mfrac", 1) => Some("Denominator"),
        ("msqrt", 0) => Some("Radicand"),
        ("mroot", 0) => Some("Radicand"),
        ("mroot", 1) => Some("Index"),
        ("msup", 0) | ("msub", 0) | ("msubsup", 0) => Some("Base"),
        ("msup", 1) => Some("Exponent"),
        ("msub", 1) | ("msubsup", 1) => Some("Subscript"),
        ("msubsup", 2) => Some("Superscript"),
        ("munder", 0) | ("mover", 0) | ("munderover", 0) => Some("Base"),
        ("munder", 1) | ("munderover", 1) => Some("Under"),
        ("mover", 1) => Some("Over"),
        ("munderover", 2) => Some("Over"),
        ("mfenced", _) | ("mtd", _) => None,
        _ => None,
    }
}

/// How deep, and how many parts, are explored: no real equation comes near either.
const MAX_EXPLORE_DEPTH: usize = 16;
const MAX_EXPLORE_NODES: usize = 1000;

/// The equation as a tree of its parts: the structure of its MathML (a fraction's numerator and
/// denominator, a root's radicand, the terms of a row), with each part spoken, and brailled, by MathCAT,
/// exactly as its navigation and the NVDA add-on would give them.
///
/// (MathCAT's own step-by-step navigation is not a tree: its groupings for speech - "negative b" - are not
/// the nesting of the MathML, so walking it with Zoom In and Next puts parts under the wrong parents.)
pub(crate) fn explore_tree(mathml: &str) -> Result<ExploreNode, String> {
    #[cfg(test)]
    let _one_at_a_time = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prefs = wanted_prefs();
    let mathml = mathml.to_string();
    on_worker(move || -> Result<ExploreNode, String> {
        init()?;
        apply_prefs(&prefs)?;
        let err = |e: libmathcat::errors::Error| libmathcat::errors_to_string(&e);
        // MathCAT gives every element an id, which is how a part is found again to be spoken.
        let canonical = libmathcat::interface::set_mathml(&mathml).map_err(err)?;
        let whole = libmathcat::interface::get_spoken_text().map_err(err)?;
        let braille = libmathcat::interface::get_navigation_braille().unwrap_or_default();
        let root = scanmaster_core::xmltree::parse(canonical.as_bytes()).map_err(|e| format!("the equation could not be read: {e}"))?;
        let mut count = 1;
        let mut children = explore_parts(&root, 0, &mut count);
        // The one part that is the whole equation (its outermost row) is the equation itself.
        while children.len() == 1 && children[0].spoken == one_line(&whole) && !children[0].children.is_empty() {
            children = std::mem::take(&mut children[0].children);
        }
        Ok(ExploreNode { role: None, spoken: one_line(&whole), braille, children })
    })
    .unwrap_or_else(|| Err("the MathCAT thread stopped".into()))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How the part with this id is spoken and brailled.
fn read_part(id: Option<&str>) -> (String, String) {
    let Some(id) = id else { return (String::new(), String::new()) };
    if libmathcat::interface::set_navigation_node(id, 0).is_err() {
        return (String::new(), String::new());
    }
    let spoken = libmathcat::interface::do_navigate_command("ReadCurrent").map(|s| one_line(&s)).unwrap_or_default();
    let braille = libmathcat::interface::get_navigation_braille().unwrap_or_default();
    (spoken, braille)
}

/// The parts directly inside `element`.
fn explore_parts(element: &scanmaster_core::xmltree::XmlNode, depth: usize, count: &mut usize) -> Vec<ExploreNode> {
    let name = element.name.rsplit(':').next().unwrap_or(&element.name);
    let mut out = Vec::new();
    let mut index = 0;
    for child in &element.children {
        let mut parts = explore_part(child, depth, count);
        if !matches!(child.name.as_str(), "annotation" | "annotation-xml") {
            // The part that stands in this place (a row that only groups hands its one part up).
            if parts.len() == 1 {
                parts[0].role = parts[0].role.or(role_in(name, index));
            }
            index += 1;
        }
        out.extend(parts);
    }
    out
}

/// `element` as a part (or, for a row that only groups, the parts inside it).
fn explore_part(element: &scanmaster_core::xmltree::XmlNode, depth: usize, count: &mut usize) -> Vec<ExploreNode> {
    let name = element.name.rsplit(':').next().unwrap_or(&element.name);
    if matches!(name, "annotation" | "annotation-xml") || depth >= MAX_EXPLORE_DEPTH || *count >= MAX_EXPLORE_NODES {
        return Vec::new();
    }
    let transparent = matches!(name, "mrow" | "mstyle" | "mpadded" | "semantics" | "math");
    let mut children = explore_parts(element, depth + 1, count);
    // A row of one part is that part: the row only groups.
    if transparent && children.len() <= 1 {
        return children;
    }
    // The invisible operators (times, function application, separator, plus) are nothing to stop at.
    if element.children.is_empty() && !element.text.is_empty() && element.text.chars().all(|c| ('\u{2061}'..='\u{2064}').contains(&c)) {
        return Vec::new();
    }
    let (spoken, braille) = read_part(element.attr("id"));
    if spoken.is_empty() && children.is_empty() {
        return Vec::new();
    }
    // A symbol that is read as its whole part adds nothing (the minus of "negative b" is read "negative b",
    // as MathCAT's navigation does not stop on it either).
    children.retain(|c| !(c.children.is_empty() && c.spoken == spoken));
    *count += 1;
    vec![ExploreNode { role: None, spoken, braille, children }]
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

    /// The tree of the quadratic formula, printed: `cargo test explore_tree_of -- --nocapture`.
    #[test]
    fn explore_tree_of_the_quadratic_formula_has_its_parts_under_the_right_parents() {
        let tree = super::explore_tree(QUADRATIC).expect("a tree");
        fn show(n: &super::ExploreNode, depth: usize) {
            eprintln!("{}{} [{}]", "  ".repeat(depth), n.spoken, n.braille);
            for c in &n.children {
                show(c, depth + 1);
            }
        }
        show(&tree, 0);
        // x, equals, the fraction.
        assert_eq!(tree.children.len(), 3, "{:?}", tree.children.iter().map(|c| &c.spoken).collect::<Vec<_>>());
        assert_eq!(tree.children[0].spoken, "x");
        assert!(tree.children[0].children.is_empty(), "a symbol has no parts");
        let fraction = &tree.children[2];
        assert_eq!(fraction.children.len(), 2, "numerator and denominator");
        // The numerator: negative b, plus or minus, the square root.
        let numerator = &fraction.children[0];
        assert_eq!(numerator.children.len(), 3, "{:?}", numerator.children.iter().map(|c| &c.spoken).collect::<Vec<_>>());
        assert_eq!(numerator.children[0].spoken, "negative b");
        assert_eq!(numerator.children[0].children.len(), 1, "b, the minus being part of how it is read");
        let root = &numerator.children[2];
        assert!(root.spoken.contains("square root"), "{}", root.spoken);
        assert_eq!(root.children.len(), 1, "its radicand, one part");
        // The denominator: 2 and a, and nothing of the numerator ends up under it.
        let denominator = &fraction.children[1];
        assert_eq!(denominator.children.iter().map(|c| c.spoken.as_str()).collect::<Vec<_>>(), ["2", "a"]);
        // Every part is read, and every part has braille.
        fn all_read(n: &super::ExploreNode) -> bool {
            !n.spoken.is_empty() && !n.braille.is_empty() && n.children.iter().all(all_read)
        }
        assert!(all_read(&tree));
    }
}
