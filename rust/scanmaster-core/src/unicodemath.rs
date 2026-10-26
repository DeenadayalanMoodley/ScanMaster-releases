//! An equation in Word's linear format (UnicodeMath): the same equation as plain text, which Word
//! builds up into the professional format when asked. `x=(-b±√(b^2-4ac))/(2a)` is the linear form
//! of the quadratic formula. Written as one run of an Office Math element, it is what Word keeps
//! for an equation shown in the linear format.
//!
//! The forms are the ones Word itself writes when an equation is converted to linear (checked
//! against Word for every kind below): fractions `a/b`, scripts `x^2` and `x_i`, roots `√(x)`
//! and `∛(x)`, sums and integrals `∑_(i=1)^n▒i`, matrices `■(a&b@c&d)`, accents on a letter,
//! `¯` and `▁` for a line over or under a group, braces `⏞(a+b)┴n`, boxes `▭x`.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::xmltree::XmlNode;

static LINEAR_IN_WORD: AtomicBool = AtomicBool::new(false);

/// Whether equations are written to Word documents in the linear format (instead of built up).
pub fn set_word_linear(on: bool) {
    LINEAR_IN_WORD.store(on, Ordering::Relaxed);
}

pub fn word_linear() -> bool {
    LINEAR_IN_WORD.load(Ordering::Relaxed)
}

/// The linear (UnicodeMath) text of `mathml`; `None` if it isn't well-formed MathML.
pub fn mathml_to_unicodemath(mathml: &str) -> Option<String> {
    let root = crate::xmltree::parse(mathml.as_bytes()).ok()?;
    if root.name != "math" {
        return None;
    }
    Some(row(&root.children).trim().to_string())
}

fn is_large_op(op: &str) -> bool {
    op.chars().next().is_some_and(|c| matches!(c, '\u{2211}' | '\u{220F}' | '\u{2210}' | '\u{22C0}'..='\u{22C3}' | '\u{2A00}'..='\u{2A0C}' | '\u{222B}'..='\u{2233}'))
}

fn is_big_op_scripts(n: &XmlNode) -> bool {
    matches!(n.name.as_str(), "msup" | "msub" | "msubsup" | "munder" | "mover" | "munderover")
        && n.children.first().is_some_and(|b| b.name == "mo" && is_large_op(b.text.trim()))
}

/// `s` as one unit: a plain run of letters and digits, or already bracketed, stays; the rest is
/// put in brackets.
fn group(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() || s.chars().all(|c| c.is_alphanumeric() || c == '.') {
        return s.to_string();
    }
    if s.starts_with('(') && s.ends_with(')') {
        let mut depth = 0;
        let mut closes_at_end = true;
        for (i, c) in s.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 != s.len() {
                        closes_at_end = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if closes_at_end {
            return s.to_string();
        }
    }
    // A brace or root already carries its own brackets.
    if (s.starts_with('\u{23DE}') || s.starts_with('\u{23DF}') || s.starts_with('\u{221A}')) && s.ends_with(')') {
        return s.to_string();
    }
    format!("({s})")
}

fn row(nodes: &[XmlNode]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < nodes.len() {
        if is_big_op_scripts(&nodes[i]) {
            let n = &nodes[i];
            let op = n.children[0].text.trim().to_string();
            let child = |k: usize| n.children.get(k).map(one).unwrap_or_default();
            let (sub, sup) = match n.name.as_str() {
                "msub" | "munder" => (child(1), String::new()),
                "msup" | "mover" => (String::new(), child(1)),
                _ => (child(1), child(2)),
            };
            out.push_str(&op);
            if !sub.is_empty() {
                out.push_str(&format!("_{}", group(&sub)));
            }
            if !sup.is_empty() {
                out.push_str(&format!("^{}", group(&sup)));
            }
            out.push('\u{2592}');
            if let Some(operand) = nodes.get(i + 1) {
                let text = one(operand);
                let text = text.trim();
                // Word's own form: no brackets round the operand (it ends at an equals sign or the like).
                out.push_str(text);
            }
            i += 2;
            continue;
        }
        out.push_str(&one(&nodes[i]));
        i += 1;
    }
    out
}

fn kid(n: &XmlNode, i: usize) -> String {
    n.children.get(i).map(one).unwrap_or_default()
}

/// A combining accent for a spacing one over a base.
fn combining(accent: &str) -> Option<char> {
    Some(match accent {
        "^" | "\u{02C6}" | "\u{0302}" => '\u{0302}',
        "~" | "\u{02DC}" | "\u{0303}" => '\u{0303}',
        "\u{02D9}" | "." | "\u{0307}" => '\u{0307}',
        "\u{00A8}" | "\u{0308}" => '\u{0308}',
        "\u{2192}" | "\u{20D7}" => '\u{20D7}',
        "\u{02C7}" | "\u{030C}" => '\u{030C}',
        "\u{00B4}" | "\u{0301}" => '\u{0301}',
        "`" | "\u{0300}" => '\u{0300}',
        "\u{02D8}" | "\u{0306}" => '\u{0306}',
        _ => return None,
    })
}

fn one(n: &XmlNode) -> String {
    match n.name.as_str() {
        "mi" | "mn" => n.text.trim().to_string(),
        "mtext" | "ms" => {
            let t = n.text.trim();
            if t.is_empty() { " ".into() } else { format!("\"{t}\"") }
        }
        "mo" => match n.text.trim() {
            "\u{2061}" => " ".into(),
            "\u{2062}" | "\u{2063}" | "\u{2064}" => String::new(),
            t if t.chars().count() > 1 && t.chars().all(char::is_alphabetic) => format!("{t} "),
            t => t.to_string(),
        },
        "mspace" => " ".into(),
        "mphantom" | "none" | "mprescripts" | "annotation" | "annotation-xml" => String::new(),
        "semantics" => n.children.first().map(one).unwrap_or_default(),
        "mfrac" => {
            let (a, b) = (kid(n, 0), kid(n, 1));
            if n.attr("linethickness").is_some_and(|t| t == "0" || t == "0px") {
                format!("{}\u{00A6}{}", group(&a), group(&b))
            } else {
                format!("{}/{}", group(&a), group(&b))
            }
        }
        "msup" => format!("{}^{}", group(&kid(n, 0)), group(&kid(n, 1))),
        "msub" => format!("{}_{}", group(&kid(n, 0)), group(&kid(n, 1))),
        "msubsup" => format!("{}_{}^{}", group(&kid(n, 0)), group(&kid(n, 1)), group(&kid(n, 2))),
        "msqrt" => format!("\u{221A}({})", row(&n.children).trim()),
        "mroot" => {
            let (base, index) = (kid(n, 0), kid(n, 1));
            match index.trim() {
                "3" => format!("\u{221B}({})", base.trim()),
                "4" => format!("\u{221C}({})", base.trim()),
                i => format!("\u{221A}({i}&{})", base.trim()),
            }
        }
        "mover" | "munder" | "munderover" => scripts_over_under(n),
        "mmultiscripts" => {
            let rest: Vec<&XmlNode> = n.children.iter().skip(1).filter(|c| c.name != "mprescripts").collect();
            let mut out = group(&kid(n, 0));
            if let Some(s) = rest.first() {
                out.push_str(&format!("_{}", group(&one(s))));
            }
            if let Some(s) = rest.get(1) {
                out.push_str(&format!("^{}", group(&one(s))));
            }
            out
        }
        "mtable" => {
            let rows: Vec<String> = n
                .children
                .iter()
                .filter(|r| r.name == "mtr" || r.name == "mlabeledtr")
                .map(|r| r.children.iter().filter(|c| c.name == "mtd").map(|c| row(&c.children).trim().to_string()).collect::<Vec<_>>().join("&"))
                .collect();
            format!("\u{25A0}({})", rows.join("@"))
        }
        "menclose" => format!("\u{25AD}({})", row(&n.children).trim()),
        "mfenced" => {
            let open = n.attr("open").unwrap_or("(");
            let close = n.attr("close").unwrap_or(")");
            let sep = n.attr("separators").unwrap_or(",").trim().chars().next().map(String::from).unwrap_or_default();
            let items: Vec<String> = n.children.iter().map(one).collect();
            format!("{open}{}{close}", items.join(&sep))
        }
        _ => row(&n.children),
    }
}

fn scripts_over_under(n: &XmlNode) -> String {
    let base = kid(n, 0);
    let mo_text = |i: usize| n.children.get(i).filter(|c| c.name == "mo").map(|c| c.text.trim().to_string());
    match n.name.as_str() {
        "mover" => {
            let over = kid(n, 1);
            if let Some(c) = mo_text(1) {
                if c == "\u{23DE}" {
                    return format!("\u{23DE}({})", base.trim());
                }
                if matches!(c.as_str(), "\u{00AF}" | "\u{203E}" | "\u{0305}" | "\u{0304}") {
                    // An accent on one letter, a line over a longer stretch.
                    return if base.trim().chars().count() == 1 { format!("{}\u{0305}", base.trim()) } else { format!("\u{00AF}{}", group(&base)) };
                }
                if let Some(mark) = combining(&c) {
                    return if base.chars().count() == 1 { format!("{base}{mark}") } else { format!("{}{mark}", group(&base)) };
                }
            }
            format!("{}\u{2534}{}", group(&base), group(&over))
        }
        "munder" => {
            let under = kid(n, 1);
            if let Some(c) = mo_text(1) {
                if c == "\u{23DF}" {
                    return format!("\u{23DF}({})", base.trim());
                }
                if matches!(c.as_str(), "\u{0332}" | "_" | "\u{0331}") {
                    return format!("\u{2581}{}", group(&base));
                }
            }
            // `lim` and the like keep the word in brackets, as Word writes them.
            let b = if base.trim().chars().count() > 1 && base.trim().chars().all(char::is_alphabetic) { format!("({})", base.trim()) } else { group(&base) };
            format!("{b}\u{252C}{}", group(&under))
        }
        _ => format!("{}_{}^{}", group(&base), group(&kid(n, 1)), group(&kid(n, 2))),
    }
}

/// An Office Math element holding `mathml` in the linear format, `None` if it isn't MathML.
pub fn mathml_to_omml_linear(mathml: &str) -> Option<String> {
    let text = mathml_to_unicodemath(mathml)?;
    let run = format!("<m:r><m:t xml:space=\"preserve\">{}</m:t></m:r>", crate::math::escape_text(&text));
    let math = format!("<m:oMath>{run}</m:oMath>");
    Some(if crate::math::is_display(mathml) { format!("<m:oMathPara>{math}</m:oMathPara>") } else { math })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn um(latex: &str) -> String {
        mathml_to_unicodemath(&crate::math::latex_to_mathml(latex, false).unwrap()).unwrap()
    }

    #[test]
    fn the_linear_forms_are_those_word_writes() {
        assert_eq!(um(r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}"), "x=(−b±√(b^2−4ac))/2a");
        assert_eq!(um(r"\frac{a}{b}"), "a/b");
        assert_eq!(um(r"x_i^2"), "x_i^2");
        assert_eq!(um(r"\sum_{i=1}^{n} i"), "∑_(i=1)^n▒i");
        assert_eq!(um(r"\sqrt[3]{x+1}"), "∛(x+1)");
        assert_eq!(um(r"\overline{AB}"), "¯AB");
    }

    #[test]
    fn a_linear_equation_is_one_run_of_text() {
        let mathml = crate::math::latex_to_mathml("a=b", true).unwrap();
        let omml = mathml_to_omml_linear(&mathml).unwrap();
        assert_eq!(omml, "<m:oMathPara><m:oMath><m:r><m:t xml:space=\"preserve\">a=b</m:t></m:r></m:oMath></m:oMathPara>");
        assert!(!omml.contains("<m:f>"));
        let inline = mathml_to_omml_linear(&crate::math::latex_to_mathml(r"x^2", false).unwrap()).unwrap();
        assert!(inline.starts_with("<m:oMath>") && inline.contains("x^2"), "{inline}");
    }
}
