//! Insert > Explore Equation: moving through an equation as a screen reader user does with MathCAT in
//! NVDA or Math in JAWS.
//!
//! * First the whole equation is said, and the cursor is on its first symbol. **Left** and **Right**
//!   move one symbol (a number, a letter, a sign) at a time through the whole equation, saying where a
//!   fraction, root, power or other part starts and ends on the way ("in numerator", "out of numerator").
//! * **Down** goes into the part the cursor is in (a fraction's numerator, what is under a root). From
//!   then on the symbols only move inside that part, and say "start of numerator" / "end of numerator"
//!   at its edges. **Up** comes back out.
//! * **Ctrl+Right** and **Ctrl+Left** move from element to element (the next or previous part at the
//!   level you are on, a whole fraction or root at a time), reading the whole element; the symbol keys
//!   then read it symbol by symbol. At the last element of a part, they go on to the next part of the
//!   fraction or root (numerator to denominator).
//! * **Space** reads the symbol again, **R** reads the part you are in, **W** the whole equation.
//! * **Home** and **End** go to the first and last symbol of the part.
//!
//! The movement is done here, on the MathML; MathCAT says each symbol or part and gives its braille.

use std::cell::RefCell;

use scanmaster_core::xmltree::XmlNode;

const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

struct State {
    root: XmlNode,
    /// The part being explored (a path of child indices from the root; empty is the whole equation).
    scope: Vec<usize>,
    /// The symbol the cursor is on (a path to a leaf inside the scope).
    cursor: Vec<usize>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn is_leaf(n: &XmlNode) -> bool {
    matches!(n.name.as_str(), "mi" | "mn" | "mo" | "mtext" | "ms")
}

/// Leaves that say nothing (invisible operators, empty text) and elements that are not part of the
/// reading are left out.
fn is_skipped(n: &XmlNode) -> bool {
    match n.name.as_str() {
        "annotation" | "annotation-xml" | "mspace" | "mprescripts" | "none" | "mphantom" => true,
        name if matches!(name, "mi" | "mn" | "mo" | "mtext" | "ms") => {
            let t = n.text.trim();
            t.is_empty() || t.chars().all(|c| matches!(c, '\u{2061}' | '\u{2062}' | '\u{2063}' | '\u{2064}'))
        }
        _ => false,
    }
}

fn clean(n: &XmlNode) -> Option<XmlNode> {
    if is_skipped(n) {
        return None;
    }
    if n.name == "semantics" {
        return n.children.first().and_then(clean);
    }
    Some(XmlNode { name: n.name.clone(), attrs: n.attrs.clone(), text: n.text.clone(), children: n.children.iter().filter_map(clean).collect() })
}

fn node_at<'a>(root: &'a XmlNode, path: &[usize]) -> &'a XmlNode {
    let mut n = root;
    for &i in path {
        n = &n.children[i];
    }
    n
}

/// The name of a part of an equation that can be gone into, from where it is.
fn part_name(root: &XmlNode, path: &[usize]) -> Option<String> {
    let n = node_at(root, path);
    match n.name.as_str() {
        "msqrt" => return Some("square root".into()),
        "menclose" => return Some("box".into()),
        "mfenced" => return Some("brackets".into()),
        "mtd" => {
            if path.len() >= 2 {
                let (row, col) = (path[path.len() - 2] + 1, path[path.len() - 1] + 1);
                return Some(format!("row {row}, column {col}"));
            }
            return Some("cell".into());
        }
        _ => {}
    }
    let (&index, parent_path) = path.split_last()?;
    let parent = node_at(root, parent_path);
    let name = match (parent.name.as_str(), index) {
        ("mfrac", 0) => "numerator",
        ("mfrac", 1) => "denominator",
        ("mroot", 0) => "radicand",
        ("mroot", 1) => "index",
        ("msup", 0) | ("msub", 0) | ("msubsup", 0) | ("munder", 0) | ("mover", 0) | ("munderover", 0) | ("mmultiscripts", 0) => "base",
        ("msup", 1) | ("msubsup", 2) => "superscript",
        ("msub", 1) | ("msubsup", 1) => "subscript",
        ("munder", 1) | ("munderover", 1) => "underscript",
        ("mover", 1) | ("munderover", 2) => "overscript",
        _ => return None,
    };
    Some(name.to_string())
}

/// Paths to every symbol under `scope`, in the order they are written.
fn leaves(root: &XmlNode, scope: &[usize]) -> Vec<Vec<usize>> {
    fn walk(n: &XmlNode, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if is_leaf(n) {
            out.push(path.clone());
            return;
        }
        for (i, c) in n.children.iter().enumerate() {
            path.push(i);
            walk(c, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    let mut path = scope.to_vec();
    walk(node_at(root, scope), &mut path, &mut out);
    out
}

fn first_leaf(root: &XmlNode, path: &[usize]) -> Option<Vec<usize>> {
    leaves(root, path).into_iter().next()
}

fn last_leaf(root: &XmlNode, path: &[usize]) -> Option<Vec<usize>> {
    leaves(root, path).pop()
}

fn xml_of(n: &XmlNode) -> String {
    format!("<math xmlns=\"{MATHML_NS}\">{}</math>", n.to_xml_string(None))
}

/// What MathCAT says, and the braille, for a node.
fn say(n: &XmlNode) -> (String, String) {
    match crate::math_speech::speak_and_braille(&xml_of(n)) {
        Ok(r) => r,
        Err(_) => (n.text.trim().to_string(), String::new()),
    }
}

fn scope_name(root: &XmlNode, scope: &[usize]) -> String {
    if scope.is_empty() {
        "equation".into()
    } else {
        part_name(root, scope).unwrap_or_else(|| "group".into())
    }
}

/// How many symbols a part holds (a base of one symbol is not worth announcing).
fn size(root: &XmlNode, path: &[usize]) -> usize {
    leaves(root, path).len()
}

/// "in numerator", "out of root"... for going from one symbol to another inside the scope.
fn cues(root: &XmlNode, scope: &[usize], from: &[usize], to: &[usize]) -> String {
    let common = from.iter().zip(to).take_while(|(a, b)| a == b).count().max(scope.len());
    let mut out: Vec<String> = Vec::new();
    // Parts the cursor leaves, innermost first.
    for len in (common + 1..=from.len()).rev() {
        let p = &from[..len];
        if let Some(name) = part_name(root, p) {
            if name != "base" || size(root, p) > 1 {
                out.push(format!("out of {name}"));
            }
        }
    }
    // Parts it enters, outermost first.
    for len in common + 1..=to.len() {
        let p = &to[..len];
        if let Some(name) = part_name(root, p) {
            if name != "base" || size(root, p) > 1 {
                out.push(format!("in {name}"));
            }
        }
    }
    out.join("; ")
}

fn join(cue: &str, spoken: &str) -> String {
    if cue.is_empty() {
        spoken.to_string()
    } else {
        format!("{cue}; {spoken}")
    }
}

/// Starts exploring `mathml`: what to say first, and the braille of the whole equation.
pub(crate) fn explore_start(mathml: &str) -> Result<(String, String), String> {
    let parsed = scanmaster_core::xmltree::parse(mathml.as_bytes()).map_err(|e| e.to_string())?;
    if parsed.name != "math" {
        return Err("this is not an equation".into());
    }
    let root = clean(&parsed).ok_or("the equation is empty")?;
    let cursor = first_leaf(&root, &[]).ok_or("the equation is empty")?;
    let (whole, braille) = say(&root);
    let (first, _) = say(node_at(&root, &cursor));
    STATE.with(|s| *s.borrow_mut() = Some(State { root, scope: Vec::new(), cursor }));
    Ok((format!("{whole}. First symbol: {first}"), braille))
}

pub(crate) fn explore_end() {
    STATE.with(|s| *s.borrow_mut() = None);
}

/// A key pressed while exploring (Windows virtual-key code): what to say, and the braille of where
/// it now is. An empty answer means the key does nothing here.
pub(crate) fn explore_key(vk: u16, shift: bool, ctrl: bool, _alt: bool) -> Result<(String, String), String> {
    STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let st = guard.as_mut().ok_or("not exploring an equation")?;
        match vk {
            0x27 | 0x25 if ctrl => element_move(st, vk == 0x27),
            0x27 | 0x25 => symbol_move(st, vk == 0x27),
            0x24 | 0x23 => {
                let all = leaves(&st.root, &st.scope);
                let to = if vk == 0x24 { all.first() } else { all.last() }.cloned().ok_or("nothing to move to")?;
                let cue = cues(&st.root, &st.scope, &st.cursor, &to);
                st.cursor = to;
                let (spoken, braille) = say(node_at(&st.root, &st.cursor));
                Ok((join(&cue, &spoken), braille))
            }
            0x28 => go_in(st),
            0x26 => go_out(st),
            0x20 => Ok(say(node_at(&st.root, &st.cursor))),
            0x52 => {
                let (spoken, braille) = say(node_at(&st.root, &st.scope));
                Ok((format!("{}: {spoken}", scope_name(&st.root, &st.scope)), braille))
            }
            0x57 => Ok(say(&st.root)),
            _ => {
                let _ = shift;
                Ok((String::new(), String::new()))
            }
        }
    })
}

/// Left and Right: the previous or next symbol inside the part being explored.
fn symbol_move(st: &mut State, forward: bool) -> Result<(String, String), String> {
    let all = leaves(&st.root, &st.scope);
    let at = all.iter().position(|p| *p == st.cursor).unwrap_or(0);
    let name = scope_name(&st.root, &st.scope);
    let next = if forward { at + 1 } else { at.wrapping_sub(1) };
    let Some(to) = all.get(next).cloned() else {
        let edge = if forward { format!("end of {name}") } else { format!("start of {name}") };
        let braille = say(node_at(&st.root, &st.cursor)).1;
        return Ok((edge, braille));
    };
    let cue = cues(&st.root, &st.scope, &st.cursor, &to);
    st.cursor = to;
    let (spoken, braille) = say(node_at(&st.root, &st.cursor));
    Ok((join(&cue, &spoken), braille))
}

/// Where the elements of the part are: the part itself, or the group that is all of it (a root's
/// contents come wrapped in one).
fn container(root: &XmlNode, scope: &[usize]) -> Vec<usize> {
    let mut path = scope.to_vec();
    loop {
        let n = node_at(root, &path);
        if n.children.len() == 1 && n.children[0].name == "mrow" && part_name(root, &[path.clone(), vec![0]].concat()).is_none() {
            path.push(0);
        } else {
            return path;
        }
    }
}

/// The element of the part (one of its direct pieces) that the cursor is in.
fn current_element(st: &State) -> Option<Vec<usize>> {
    let base = container(&st.root, &st.scope);
    (st.cursor.len() > base.len()).then(|| st.cursor[..base.len() + 1].to_vec())
}

/// Ctrl+Right and Ctrl+Left: the next or previous element, read whole.
fn element_move(st: &mut State, forward: bool) -> Result<(String, String), String> {
    let base = container(&st.root, &st.scope);
    let scope_node = node_at(&st.root, &base);
    let here = current_element(st).map(|p| p[base.len()]).unwrap_or(0);
    let next = if forward { here as isize + 1 } else { here as isize - 1 };
    if next >= 0 && (next as usize) < scope_node.children.len() {
        let mut path = base.clone();
        path.push(next as usize);
        let Some(first) = first_leaf(&st.root, &path) else { return Ok((String::new(), String::new())) };
        let cue = cues(&st.root, &st.scope, &st.cursor, &first);
        st.cursor = first;
        let (spoken, braille) = say(node_at(&st.root, &path));
        return Ok((join(&cue, &spoken), braille));
    }
    // Past the last element: on to the next part of the fraction or root, when there is one.
    if let Some((&index, parent_path)) = st.scope.split_last() {
        let parent = node_at(&st.root, parent_path);
        let sibling = if forward { index + 1 } else { index.wrapping_sub(1) };
        if sibling < parent.children.len() {
            let mut path = parent_path.to_vec();
            path.push(sibling);
            if part_name(&st.root, &path).is_some() {
                if let Some(first) = first_leaf(&st.root, &path) {
                    let name = scope_name(&st.root, &path);
                    st.scope = path.clone();
                    st.cursor = first;
                    let (spoken, braille) = say(node_at(&st.root, &path));
                    return Ok((format!("in {name}; {spoken}"), braille));
                }
            }
        }
    }
    let name = scope_name(&st.root, &st.scope);
    Ok((if forward { format!("end of {name}") } else { format!("start of {name}") }, say(node_at(&st.root, &st.cursor)).1))
}

/// Down: into the part the cursor is in.
fn go_in(st: &mut State) -> Result<(String, String), String> {
    let Some(element) = current_element(st) else { return Ok(("There is nothing inside this symbol.".into(), String::new())) };
    // Down the path of the cursor to the first part that has a name; a plain group of symbols is a part too.
    let mut path = element;
    let target = loop {
        let n = node_at(&st.root, &path);
        if is_leaf(n) {
            // The cursor's own group is the part.
            path.pop();
            break if path.len() > container(&st.root, &st.scope).len() { Some(path.clone()) } else { None };
        }
        if part_name(&st.root, &path).is_some() {
            break Some(path.clone());
        }
        if st.cursor.len() > path.len() {
            let next = st.cursor[path.len()];
            path.push(next);
        } else {
            break None;
        }
    };
    let Some(target) = target else { return Ok(("There is nothing inside this symbol.".into(), say(node_at(&st.root, &st.cursor)).1)) };
    let Some(first) = first_leaf(&st.root, &target) else { return Ok((String::new(), String::new())) };
    let name = scope_name(&st.root, &target);
    st.scope = target.clone();
    st.cursor = first;
    let (spoken, braille) = say(node_at(&st.root, &target));
    Ok((format!("in {name}; {spoken}"), braille))
}

/// Up: back out of the part being explored, to the one around it.
fn go_out(st: &mut State) -> Result<(String, String), String> {
    if st.scope.is_empty() {
        return Ok(("This is the whole equation.".into(), say(&st.root).1));
    }
    let left = scope_name(&st.root, &st.scope);
    let mut outer = st.scope.clone();
    outer.pop();
    while !outer.is_empty() && part_name(&st.root, &outer).is_none() {
        outer.pop();
    }
    st.scope = outer;
    let into = scope_name(&st.root, &st.scope);
    let (spoken, braille) = say(node_at(&st.root, &st.cursor));
    Ok((format!("out of {left}, in {into}; {spoken}"), braille))
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUADRATIC: &str = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>x</mi><mo>=</mo><mfrac><mrow><mo>\u{2212}</mo><mi>b</mi><mo>\u{00B1}</mo><msqrt><mrow><msup><mi>b</mi><mn>2</mn></msup><mo>\u{2212}</mo><mn>4</mn><mi>a</mi><mi>c</mi></mrow></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow></math>";

    fn key(vk: u16, ctrl: bool) -> String {
        explore_key(vk, false, ctrl, false).expect("a key works").0
    }

    #[test]
    fn symbols_go_through_the_whole_equation_in_order() {
        let (spoken, braille) = explore_start(QUADRATIC).unwrap();
        assert!(spoken.contains("fraction") && spoken.ends_with("First symbol: x") && !braille.is_empty(), "{spoken}");
        let walk: Vec<String> = (0..12).map(|_| key(0x27, false)).collect();
        // Every symbol once, with where the fraction, root and power start and end.
        assert!(walk[1].starts_with("in numerator"), "{walk:?}");
        assert!(walk.iter().any(|w| w.contains("in square root")) && walk.iter().any(|w| w.contains("in superscript")), "{walk:?}");
        assert!(walk.iter().any(|w| w.contains("out of square root") && w.contains("in denominator")), "{walk:?}");
        assert_eq!(key(0x27, false), "end of equation");
        assert!(key(0x25, false).len() > 0);
        explore_end();
    }

    #[test]
    fn going_down_keeps_the_symbols_inside_the_part() {
        explore_start(QUADRATIC).unwrap();
        // To the first symbol of the numerator, then in.
        key(0x27, false);
        key(0x27, false);
        let inside = key(0x28, false);
        assert!(inside.starts_with("in numerator"), "{inside}");
        // Only the numerator's symbols now: - b +- sqrt(...)  - then its end.
        let mut seen = 0;
        loop {
            let said = key(0x27, false);
            if said.starts_with("end of numerator") {
                break;
            }
            seen += 1;
            assert!(!said.contains("denominator") && seen < 20, "{said}");
        }
        assert!(seen >= 3);
        // Up: back to the whole equation, which goes on past the numerator.
        let out = key(0x26, false);
        assert!(out.starts_with("out of numerator"), "{out}");
        assert!(key(0x27, false).contains("in denominator"));
        explore_end();
    }

    #[test]
    fn control_arrows_move_by_element_and_read_it_whole() {
        explore_start(QUADRATIC).unwrap();
        // x, =, the fraction.
        assert!(!key(0x27, true).is_empty());
        let fraction = key(0x27, true);
        assert!(fraction.contains("fraction") && fraction.contains("denominator"), "{fraction}");
        explore_end();
    }

    #[test]
    fn the_part_names() {
        let root = clean(&scanmaster_core::xmltree::parse(QUADRATIC.as_bytes()).unwrap()).unwrap();
        assert_eq!(part_name(&root, &[0, 2, 0]).as_deref(), Some("numerator"));
        assert_eq!(part_name(&root, &[0, 2, 1]).as_deref(), Some("denominator"));
        assert_eq!(part_name(&root, &[0, 2, 0, 3]).as_deref(), Some("square root"));
        assert_eq!(part_name(&root, &[0]), None);
    }
}
