//! Equations. A document keeps each equation as MathML on its run
//! (`Run::math`), with a readable one-line form as the run's text - what the
//! editor shows and what a screen reader reads character by character. The
//! MathML is what speech (MathCAT) and export use.
//!
//! - `omml_to_mathml`: Word's Office Math (`<m:oMath>`) to MathML. Fractions,
//!   scripts, roots, big operators, brackets, functions, limits, accents,
//!   bars, group characters, boxes, equation arrays and matrices.
//! - `mathml_to_linear`: the readable one-line form, e.g.
//!   `x = (−b ± √(b² − 4ac))/(2a)`.

use crate::xmltree::XmlNode;

pub const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// How an equation is spoken, provided by the app (MathCAT lives there) -
/// used where the core needs words for an equation, such as a tagged PDF's
/// alternative text.
static SPEECH: std::sync::OnceLock<fn(&str) -> Option<String>> = std::sync::OnceLock::new();

/// Registers how equations are spoken (once, at start-up).
pub fn set_speech_provider(speak: fn(&str) -> Option<String>) {
    let _ = SPEECH.set(speak);
}

/// `mathml` in words, when a speech provider is registered.
pub fn spoken(mathml: &str) -> Option<String> {
    SPEECH.get().and_then(|speak| speak(mathml)).filter(|t| !t.trim().is_empty())
}

// ---------------------------------------------------------------------------
// Office Math -> MathML
// ---------------------------------------------------------------------------

/// MathML for an `<m:oMath>` or `<m:oMathPara>` element (a display equation).
pub fn omml_to_mathml(node: &XmlNode) -> String {
    let display = node.name == "oMathPara";
    let mut body = String::new();
    if display {
        let maths: Vec<&XmlNode> = node.children_named("oMath").collect();
        if maths.len() > 1 {
            body.push_str("<mtable>");
            for m in maths {
                body.push_str("<mtr><mtd>");
                body.push_str(&omml_children(m));
                body.push_str("</mtd></mtr>");
            }
            body.push_str("</mtable>");
        } else if let Some(m) = maths.first() {
            body.push_str(&omml_children(m));
        }
    } else {
        body.push_str(&omml_children(node));
    }
    format!(
        "<math xmlns=\"{MATHML_NS}\"{}><mrow>{body}</mrow></math>",
        if display { " display=\"block\"" } else { "" }
    )
}

/// The children of an OMML container as MathML (no wrapper).
fn omml_children(node: &XmlNode) -> String {
    node.children.iter().map(omml_node).collect()
}

/// An OMML argument (`<m:e>`, `<m:num>`, ...) as one MathML element.
fn omml_arg(node: Option<&XmlNode>) -> String {
    match node {
        Some(n) => {
            let inner = omml_children(n);
            if inner.is_empty() { "<mrow/>".to_string() } else { format!("<mrow>{inner}</mrow>") }
        }
        None => "<mrow/>".to_string(),
    }
}

/// The `m:val` of the named property child of `pr` (e.g. `<m:chr m:val="∑"/>`).
fn prop<'a>(pr: Option<&'a XmlNode>, name: &str) -> Option<&'a str> {
    let p = pr?.child(name)?;
    Some(p.attr("m:val").or_else(|| p.attr("val")).unwrap_or(""))
}

/// An on/off property: present without a value, or with 1/on/true, is on.
fn prop_on(pr: Option<&XmlNode>, name: &str) -> bool {
    matches!(prop(pr, name), Some("" | "1" | "on" | "true"))
}

fn mo(op: &str) -> String {
    format!("<mo>{}</mo>", esc(op))
}

fn omml_node(n: &XmlNode) -> String {
    let pr = |name: &str| n.child(name);
    match n.name.as_str() {
        "r" => omml_run(n),
        "f" => {
            let fpr = pr("fPr");
            let num = omml_arg(n.child("num"));
            let den = omml_arg(n.child("den"));
            match prop(fpr, "type") {
                Some("lin") => format!("<mrow>{num}<mo>/</mo>{den}</mrow>"),
                Some("noBar") => format!("<mfrac linethickness=\"0\">{num}{den}</mfrac>"),
                Some("skw") => format!("<mfrac bevelled=\"true\">{num}{den}</mfrac>"),
                _ => format!("<mfrac>{num}{den}</mfrac>"),
            }
        }
        "sSup" => format!("<msup>{}{}</msup>", omml_arg(n.child("e")), omml_arg(n.child("sup"))),
        "sSub" => format!("<msub>{}{}</msub>", omml_arg(n.child("e")), omml_arg(n.child("sub"))),
        "sSubSup" => format!(
            "<msubsup>{}{}{}</msubsup>",
            omml_arg(n.child("e")),
            omml_arg(n.child("sub")),
            omml_arg(n.child("sup"))
        ),
        "sPre" => format!(
            "<mmultiscripts>{}<mprescripts/>{}{}</mmultiscripts>",
            omml_arg(n.child("e")),
            omml_arg(n.child("sub")),
            omml_arg(n.child("sup"))
        ),
        "rad" => {
            let hide = prop_on(pr("radPr"), "degHide");
            let deg = n.child("deg").filter(|d| !d.children.iter().all(|c| c.name.ends_with("Pr")));
            match deg {
                Some(d) if !hide => format!("<mroot>{}{}</mroot>", omml_arg(n.child("e")), omml_arg(Some(d))),
                _ => format!("<msqrt>{}</msqrt>", omml_arg(n.child("e"))),
            }
        }
        "nary" => {
            let npr = pr("naryPr");
            let chr = prop(npr, "chr").filter(|c| !c.is_empty()).unwrap_or("\u{222B}");
            let sub = (!prop_on(npr, "subHide")).then(|| omml_arg(n.child("sub")));
            let sup = (!prop_on(npr, "supHide")).then(|| omml_arg(n.child("sup")));
            let under_over = prop(npr, "limLoc") == Some("undOvr")
                || (prop(npr, "limLoc").is_none() && chr != "\u{222B}" && !('\u{222B}'..='\u{2233}').contains(&chr.chars().next().unwrap_or(' ')));
            let op = mo(chr);
            let base = match (sub, sup) {
                (Some(b), Some(t)) if under_over => format!("<munderover>{op}{b}{t}</munderover>"),
                (Some(b), Some(t)) => format!("<msubsup>{op}{b}{t}</msubsup>"),
                (Some(b), None) if under_over => format!("<munder>{op}{b}</munder>"),
                (Some(b), None) => format!("<msub>{op}{b}</msub>"),
                (None, Some(t)) if under_over => format!("<mover>{op}{t}</mover>"),
                (None, Some(t)) => format!("<msup>{op}{t}</msup>"),
                (None, None) => op,
            };
            format!("<mrow>{base}{}</mrow>", omml_arg(n.child("e")))
        }
        "d" => {
            let dpr = pr("dPr");
            let beg = prop(dpr, "begChr").unwrap_or("(");
            let end = prop(dpr, "endChr").unwrap_or(")");
            let sep = prop(dpr, "sepChr").unwrap_or("|");
            let mut out = String::from("<mrow>");
            if !beg.is_empty() {
                out.push_str(&format!("<mo fence=\"true\">{}</mo>", esc(beg)));
            }
            for (i, e) in n.children_named("e").enumerate() {
                if i > 0 && !sep.is_empty() {
                    out.push_str(&format!("<mo separator=\"true\">{}</mo>", esc(sep)));
                }
                out.push_str(&omml_arg(Some(e)));
            }
            if !end.is_empty() {
                out.push_str(&format!("<mo fence=\"true\">{}</mo>", esc(end)));
            }
            out.push_str("</mrow>");
            out
        }
        "func" => format!("<mrow>{}<mo>\u{2061}</mo>{}</mrow>", omml_arg(n.child("fName")), omml_arg(n.child("e"))),
        "limLow" => format!("<munder>{}{}</munder>", omml_arg(n.child("e")), omml_arg(n.child("lim"))),
        "limUpp" => format!("<mover>{}{}</mover>", omml_arg(n.child("e")), omml_arg(n.child("lim"))),
        "acc" => {
            let chr = prop(pr("accPr"), "chr").filter(|c| !c.is_empty()).unwrap_or("\u{0302}");
            format!("<mover accent=\"true\">{}{}</mover>", omml_arg(n.child("e")), mo(&spacing_accent(chr)))
        }
        "bar" => {
            let top = prop(pr("barPr"), "pos") == Some("top");
            if top {
                format!("<mover accent=\"true\">{}<mo>\u{00AF}</mo></mover>", omml_arg(n.child("e")))
            } else {
                format!("<munder accentunder=\"true\">{}<mo>_</mo></munder>", omml_arg(n.child("e")))
            }
        }
        "groupChr" => {
            let gpr = pr("groupChrPr");
            let chr = prop(gpr, "chr").filter(|c| !c.is_empty()).unwrap_or("\u{23DF}");
            if prop(gpr, "pos") == Some("top") {
                format!("<mover>{}{}</mover>", omml_arg(n.child("e")), mo(chr))
            } else {
                format!("<munder>{}{}</munder>", omml_arg(n.child("e")), mo(chr))
            }
        }
        "borderBox" => format!("<menclose notation=\"box\">{}</menclose>", omml_arg(n.child("e"))),
        "box" => omml_arg(n.child("e")),
        "phant" => {
            if prop(pr("phantPr"), "show").is_some_and(|v| v == "0" || v == "off" || v == "false") {
                format!("<mphantom>{}</mphantom>", omml_arg(n.child("e")))
            } else {
                omml_arg(n.child("e"))
            }
        }
        "eqArr" => {
            let rows: String = n.children_named("e").map(|e| format!("<mtr><mtd>{}</mtd></mtr>", omml_arg(Some(e)))).collect();
            format!("<mtable>{rows}</mtable>")
        }
        "m" => {
            let mut rows = String::new();
            for mr in n.children_named("mr") {
                rows.push_str("<mtr>");
                for e in mr.children_named("e") {
                    rows.push_str(&format!("<mtd>{}</mtd>", omml_arg(Some(e))));
                }
                rows.push_str("</mtr>");
            }
            format!("<mtable>{rows}</mtable>")
        }
        "oMath" => format!("<mrow>{}</mrow>", omml_children(n)),
        // Containers met out of place, and anything unknown: their content.
        "e" | "num" | "den" | "sub" | "sup" | "deg" | "lim" | "fName" => omml_children(n),
        name if name.ends_with("Pr") => String::new(),
        _ => omml_children(n),
    }
}

/// A combining accent (as Word stores them) as the spacing character MathML
/// expects over a base.
fn spacing_accent(chr: &str) -> String {
    match chr {
        "\u{0302}" => "^".into(),
        "\u{0303}" => "~".into(),
        "\u{0304}" | "\u{0305}" => "\u{00AF}".into(),
        "\u{0307}" => "\u{02D9}".into(),
        "\u{0308}" => "\u{00A8}".into(),
        "\u{030C}" => "\u{02C7}".into(),
        "\u{0301}" => "\u{00B4}".into(),
        "\u{0300}" => "`".into(),
        "\u{0306}" => "\u{02D8}".into(),
        "\u{20D7}" => "\u{2192}".into(),
        "\u{20D6}" => "\u{2190}".into(),
        other => other.to_string(),
    }
}

/// A math run (`<m:r>`): its text split into numbers, identifiers and
/// operators. Plain style (`m:sty m:val="p"`, used for function names like
/// "sin") keeps words together; normal text (`m:nor`) is `<mtext>`.
fn omml_run(r: &XmlNode) -> String {
    let text: String = r.children.iter().filter(|c| c.name == "t").map(|t| t.text.as_str()).collect();
    let rpr = r.child("rPr");
    if prop_on(rpr, "nor") {
        return if text.is_empty() { String::new() } else { format!("<mtext>{}</mtext>", esc(&text)) };
    }
    let plain = prop(rpr, "sty") == Some("p");
    tokens_to_mathml(&text, plain)
}

/// Splits math text into MathML tokens: digits (with a decimal point) are
/// `<mn>`, letters `<mi>` (each its own unless `words`), the rest `<mo>`.
pub fn tokens_to_mathml(text: &str, words: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let s = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))) {
                i += 1;
            }
            out.push_str(&format!("<mn>{}</mn>", chars[s..i].iter().collect::<String>()));
        } else if c.is_alphabetic() {
            if words {
                let s = i;
                while i < chars.len() && chars[i].is_alphabetic() {
                    i += 1;
                }
                let w: String = chars[s..i].iter().collect();
                out.push_str(&format!("<mi{}>{}</mi>", if w.chars().count() == 1 { " mathvariant=\"normal\"" } else { "" }, esc(&w)));
            } else {
                out.push_str(&format!("<mi>{}</mi>", esc(&c.to_string())));
                i += 1;
            }
        } else {
            out.push_str(&mo(&c.to_string()));
            i += 1;
        }
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `s` as XML text.
pub(crate) fn escape_text(s: &str) -> String {
    esc(s)
}

// ---------------------------------------------------------------------------
// MathML -> Office Math
// ---------------------------------------------------------------------------

/// Word's Office Math (`<m:oMath>`, in `<m:oMathPara>` for a display
/// equation) for `mathml`; `None` if it isn't well-formed MathML. The `m:`
/// prefix must be declared by the document.
pub fn mathml_to_omml(mathml: &str) -> Option<String> {
    // Word's linear format, when that is what is wanted (Preferences > Speech > Mathematics).
    if crate::unicodemath::word_linear() {
        if let Some(linear) = crate::unicodemath::mathml_to_omml_linear(mathml) {
            return Some(linear);
        }
    }
    mathml_to_omml_built_up(mathml)
}

/// The professional (built up) format: every part of the equation as its own Office Math element.
pub fn mathml_to_omml_built_up(mathml: &str) -> Option<String> {
    let root = crate::xmltree::parse(mathml.as_bytes()).ok()?;
    if root.name != "math" {
        return None;
    }
    let body = om_row(&root.children);
    let math = format!("<m:oMath>{body}</m:oMath>");
    Some(if is_display(mathml) { format!("<m:oMathPara>{math}</m:oMathPara>") } else { math })
}

fn om_row(nodes: &[XmlNode]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < nodes.len() {
        // A sum or integral takes the element after it as its operand.
        if is_big_op_scripts(&nodes[i]) {
            out.push_str(&om_scripts(&nodes[i], nodes.get(i + 1)));
            i += 2;
            continue;
        }
        out.push_str(&om(&nodes[i]));
        i += 1;
    }
    out
}

fn is_big_op_scripts(n: &XmlNode) -> bool {
    matches!(n.name.as_str(), "msup" | "msub" | "msubsup" | "munder" | "mover" | "munderover")
        && n.children.first().is_some_and(|b| b.name == "mo" && is_large_op(b.text.trim()))
}

/// An argument wrapper (`<m:e>`, `<m:num>`, ...) around `n`.
fn om_arg(tag: &str, n: Option<&XmlNode>) -> String {
    format!("<m:{tag}>{}</m:{tag}>", n.map(om).unwrap_or_default())
}

fn om_val(tag: &str, v: &str) -> String {
    format!("<m:{tag} m:val=\"{}\"/>", esc(v))
}

/// A math run: `plain` for upright text (function names, multi-letter
/// identifiers), `normal` for ordinary text.
fn om_run(text: &str, plain: bool, normal: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let rpr = if normal {
        "<m:rPr><m:nor/></m:rPr>"
    } else if plain {
        "<m:rPr><m:sty m:val=\"p\"/></m:rPr>"
    } else {
        ""
    };
    format!("<m:r>{rpr}<m:t xml:space=\"preserve\">{}</m:t></m:r>", esc(text))
}

/// The combining accent Word stores for a spacing one.
fn combining_accent(chr: &str) -> String {
    match chr {
        "^" | "\u{02C6}" => "\u{0302}".into(),
        "~" | "\u{02DC}" => "\u{0303}".into(),
        "\u{00AF}" | "\u{203E}" => "\u{0305}".into(),
        "\u{02D9}" | "." => "\u{0307}".into(),
        "\u{00A8}" => "\u{0308}".into(),
        "\u{02C7}" => "\u{030C}".into(),
        "\u{00B4}" => "\u{0301}".into(),
        "`" => "\u{0300}".into(),
        "\u{02D8}" => "\u{0306}".into(),
        "\u{2192}" => "\u{20D7}".into(),
        "\u{2190}" => "\u{20D6}".into(),
        other => other.to_string(),
    }
}

fn is_fence(n: &XmlNode, open: bool) -> bool {
    n.name == "mo" && {
        let t = n.text.trim();
        if open { matches!(t, "(" | "[" | "{" | "|" | "\u{2016}" | "\u{27E8}" | "\u{2329}" | "\u{230A}" | "\u{2308}") } else { matches!(t, ")" | "]" | "}" | "|" | "\u{2016}" | "\u{27E9}" | "\u{232A}" | "\u{230B}" | "\u{2309}") }
    }
}

fn om(n: &XmlNode) -> String {
    let child = |i: usize| n.children.get(i);
    match n.name.as_str() {
        "mi" => {
            let t = n.text.trim();
            om_run(t, t.chars().count() > 1 || n.attr("mathvariant") == Some("normal"), false)
        }
        "mn" => om_run(n.text.trim(), false, false),
        "mo" => match n.text.trim() {
            "\u{2061}" | "\u{2062}" | "\u{2063}" | "\u{2064}" => String::new(),
            // A function name (sin, lim) is upright, as Word writes it.
            t => om_run(t, t.chars().count() > 1 && t.chars().all(char::is_alphabetic), false),
        },
        "mtext" | "ms" => om_run(&n.text, false, true),
        "mspace" | "none" | "mprescripts" | "annotation" | "annotation-xml" => String::new(),
        "semantics" => n.children.first().map(om).unwrap_or_default(),
        "mfrac" => {
            let ty = if n.attr("linethickness").is_some_and(|t| t == "0" || t == "0px") {
                om_val("type", "noBar")
            } else if n.attr("bevelled") == Some("true") {
                om_val("type", "skw")
            } else {
                String::new()
            };
            let pr = if ty.is_empty() { String::new() } else { format!("<m:fPr>{ty}</m:fPr>") };
            format!("<m:f>{pr}{}{}</m:f>", om_arg("num", child(0)), om_arg("den", child(1)))
        }
        "msqrt" => format!("<m:rad><m:radPr>{}</m:radPr><m:deg/><m:e>{}</m:e></m:rad>", om_val("degHide", "1"), om_row(&n.children)),
        "mroot" => format!("<m:rad>{}{}</m:rad>", om_arg("deg", child(1)), om_arg("e", child(0))),
        "msup" | "msub" | "msubsup" | "munder" | "mover" | "munderover" => om_scripts(n, None),
        "mmultiscripts" => {
            let rest: Vec<&XmlNode> = n.children.iter().skip(1).collect();
            let pre_at = rest.iter().position(|c| c.name == "mprescripts");
            match pre_at {
                Some(i) => format!(
                    "<m:sPre>{}{}{}</m:sPre>",
                    om_arg("sub", rest.get(i + 1).copied()),
                    om_arg("sup", rest.get(i + 2).copied()),
                    om_arg("e", child(0))
                ),
                None => format!("<m:sSubSup>{}{}{}</m:sSubSup>", om_arg("e", child(0)), om_arg("sub", rest.first().copied()), om_arg("sup", rest.get(1).copied())),
            }
        }
        "mtable" => {
            let rows: String = n
                .children
                .iter()
                .filter(|r| r.name == "mtr" || r.name == "mlabeledtr")
                .map(|r| format!("<m:mr>{}</m:mr>", r.children.iter().filter(|c| c.name == "mtd").map(|c| format!("<m:e>{}</m:e>", om_row(&c.children))).collect::<String>()))
                .collect();
            format!("<m:m>{rows}</m:m>")
        }
        "menclose" => format!("<m:borderBox><m:e>{}</m:e></m:borderBox>", om_row(&n.children)),
        "mphantom" => format!("<m:phant><m:e>{}</m:e></m:phant>", om_row(&n.children)),
        "mfenced" => {
            let open = n.attr("open").unwrap_or("(");
            let close = n.attr("close").unwrap_or(")");
            let sep = n.attr("separators").unwrap_or(",").trim().chars().next().map(String::from).unwrap_or_default();
            let es: String = n.children.iter().map(|c| om_arg("e", Some(c))).collect();
            format!("<m:d><m:dPr>{}{}{}</m:dPr>{es}</m:d>", om_val("begChr", open), om_val("sepChr", &sep), om_val("endChr", close))
        }
        // A bracketed row is a delimiter in Word, which sizes the brackets.
        "mrow" if n.children.len() >= 2 && is_fence(&n.children[0], true) && is_fence(&n.children[n.children.len() - 1], false) => {
            let last = n.children.len() - 1;
            format!(
                "<m:d><m:dPr>{}{}</m:dPr><m:e>{}</m:e></m:d>",
                om_val("begChr", n.children[0].text.trim()),
                om_val("endChr", n.children[last].text.trim()),
                om_row(&n.children[1..last])
            )
        }
        _ => om_row(&n.children),
    }
}

/// Scripts, limits and big operators (with `operand`, what a sum or
/// integral applies to).
fn om_scripts(n: &XmlNode, operand: Option<&XmlNode>) -> String {
    let child = |i: usize| n.children.get(i);
    let base = child(0);
    // A big operator (sum, integral) with limits is an n-ary in Word.
    if let Some(op) = base.filter(|b| b.name == "mo" && is_large_op(b.text.trim())) {
        let (sub, sup) = match n.name.as_str() {
            "msub" | "munder" => (child(1), None),
            "msup" | "mover" => (None, child(1)),
            _ => (child(1), child(2)),
        };
        let lim_loc = if n.name.starts_with("mu") || n.name == "mover" { "undOvr" } else { "subSup" };
        let mut pr = format!("{}{}", om_val("chr", op.text.trim()), om_val("limLoc", lim_loc));
        if sub.is_none() {
            pr.push_str(&om_val("subHide", "1"));
        }
        if sup.is_none() {
            pr.push_str(&om_val("supHide", "1"));
        }
        return format!("<m:nary><m:naryPr>{pr}</m:naryPr>{}{}{}</m:nary>", om_arg("sub", sub), om_arg("sup", sup), om_arg("e", operand));
    }
    match n.name.as_str() {
        "msup" => format!("<m:sSup>{}{}</m:sSup>", om_arg("e", base), om_arg("sup", child(1))),
        "msub" => format!("<m:sSub>{}{}</m:sSub>", om_arg("e", base), om_arg("sub", child(1))),
        "msubsup" => format!("<m:sSubSup>{}{}{}</m:sSubSup>", om_arg("e", base), om_arg("sub", child(1)), om_arg("sup", child(2))),
        "mover" => {
            let over = child(1);
            let accent_char = over.filter(|o| o.name == "mo").map(|o| o.text.trim().to_string());
            // A brace over something is Word's group character; a line over something long is its bar.
            if let Some(c) = accent_char.as_deref() {
                if c == "\u{23DE}" {
                    return format!(
                        "<m:groupChr><m:groupChrPr>{}{}{}</m:groupChrPr>{}</m:groupChr>",
                        om_val("chr", c),
                        om_val("pos", "top"),
                        om_val("vertJc", "bot"),
                        om_arg("e", base)
                    );
                }
                let long_base = base.is_some_and(|b| b.name == "mrow" && b.children.len() > 1);
                if long_base && matches!(c, "\u{00AF}" | "\u{203E}" | "\u{0305}" | "\u{0304}") {
                    return format!("<m:bar><m:barPr>{}</m:barPr>{}</m:bar>", om_val("pos", "top"), om_arg("e", base));
                }
            }
            match accent_char {
                Some(c) if n.attr("accent") == Some("true") || matches!(c.as_str(), "^" | "~" | "\u{00AF}" | "\u{02D9}" | "\u{00A8}" | "\u{2192}" | "\u{02C7}") => {
                    format!("<m:acc><m:accPr>{}</m:accPr>{}</m:acc>", om_val("chr", &combining_accent(&c)), om_arg("e", base))
                }
                _ => format!("<m:limUpp>{}{}</m:limUpp>", om_arg("e", base), om_arg("lim", over)),
            }
        }
        "munder" => {
            let under = child(1).filter(|o| o.name == "mo").map(|o| o.text.trim());
            match under {
                // A brace under something is Word's group character; a line under it is its bar.
                Some("\u{23DF}") => format!(
                    "<m:groupChr><m:groupChrPr>{}{}{}</m:groupChrPr>{}</m:groupChr>",
                    om_val("chr", "\u{23DF}"),
                    om_val("pos", "bot"),
                    om_val("vertJc", "top"),
                    om_arg("e", base)
                ),
                Some("\u{0332}" | "_" | "\u{0331}") => format!("<m:bar><m:barPr>{}</m:barPr>{}</m:bar>", om_val("pos", "bot"), om_arg("e", base)),
                _ => format!("<m:limLow>{}{}</m:limLow>", om_arg("e", base), om_arg("lim", child(1))),
            }
        }
        _ => format!(
            "<m:limUpp><m:e><m:limLow>{}{}</m:limLow></m:e>{}</m:limUpp>",
            om_arg("e", base),
            om_arg("lim", child(1)),
            om_arg("lim", child(2))
        ),
    }
}

// ---------------------------------------------------------------------------
// LaTeX -> MathML
// ---------------------------------------------------------------------------

/// MathML for a LaTeX equation (`x^2 + \frac{a}{b}`; plain text like
/// `x^2 + y^2 = z^2` is LaTeX too), with the LaTeX kept in it as an
/// annotation (`latex_of` gets it back). `display`: a display (block)
/// equation rather than one in a line of text. Errors say what is wrong.
pub fn latex_to_mathml(latex: &str, display: bool) -> Result<String, String> {
    let latex = latex.trim();
    let latex = latex
        .strip_prefix("$$")
        .and_then(|l| l.strip_suffix("$$"))
        .or_else(|| latex.strip_prefix("\\[").and_then(|l| l.strip_suffix("\\]")))
        .or_else(|| latex.strip_prefix('$').and_then(|l| l.strip_suffix('$')))
        .or_else(|| latex.strip_prefix("\\(").and_then(|l| l.strip_suffix("\\)")))
        .unwrap_or(latex)
        .trim();
    if latex.is_empty() {
        return Err("the equation is empty".into());
    }
    let config = math_core::MathCoreConfig { xml_namespace: true, annotation: true, ..Default::default() };
    let converter = math_core::LatexToMathML::new(config).map_err(|e| format!("{:?}", e.0))?;
    let mode = if display { math_core::MathDisplay::Block } else { math_core::MathDisplay::Inline };
    let mathml = converter.convert_with_local_state(latex, mode).map_err(|e| e.to_string())?.mathml;
    // `\overline` comes out with the combining LOW line (U+0332) over the text, which draws and speaks
    // as an underline: put the overline character there. (An `munder` ends in `</munder>`, so it keeps its own.)
    let mathml = mathml.replace("\u{332}</mo></mover>", "\u{203E}</mo></mover>");
    // Checked here, so a bad equation never reaches a document.
    if crate::xmltree::parse(mathml.as_bytes()).is_err() {
        return Err("the equation could not be converted".into());
    }
    Ok(mathml)
}

/// The LaTeX an equation was made from, when its MathML keeps it.
pub fn latex_of(mathml: &str) -> Option<String> {
    let root = crate::xmltree::parse(mathml.as_bytes()).ok()?;
    fn find(n: &XmlNode) -> Option<String> {
        if n.name == "annotation" && n.attr("encoding").is_some_and(|e| e.contains("tex")) {
            return Some(n.text.trim().to_string());
        }
        n.children.iter().find_map(find)
    }
    find(&root).filter(|t| !t.is_empty())
}

// ---------------------------------------------------------------------------
// MathML -> readable one-line text
// ---------------------------------------------------------------------------

/// The readable one-line form of `mathml` - what the editor shows. `None`
/// when it isn't well-formed MathML.
pub fn mathml_to_linear(mathml: &str) -> Option<String> {
    let root = crate::xmltree::parse(mathml.as_bytes()).ok()?;
    if root.name != "math" {
        return None;
    }
    let text = linear(&root);
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Whether `mathml` is a display (block) equation rather than inline.
pub fn is_display(mathml: &str) -> bool {
    let head = &mathml[..mathml.find('>').unwrap_or(mathml.len())];
    head.contains("display=\"block\"") || head.contains("display='block'")
}

fn kids(n: &XmlNode) -> impl Iterator<Item = &XmlNode> {
    n.children.iter()
}

fn nth(n: &XmlNode, i: usize) -> String {
    n.children.get(i).map(linear).unwrap_or_default()
}

/// Spaced binary and relation operators.
fn spaced(op: &str) -> bool {
    matches!(
        op,
        "=" | "+" | "-" | "\u{2212}" | "\u{00B1}" | "\u{2213}" | "\u{00D7}" | "\u{00F7}" | "<" | ">" | "\u{2264}" | "\u{2265}"
            | "\u{2260}" | "\u{2248}" | "\u{2261}" | "\u{2192}" | "\u{21D2}" | "\u{21D4}" | "\u{2208}" | "\u{2209}" | "\u{2282}"
            | "\u{2286}" | "\u{222A}" | "\u{2229}" | "\u{221D}" | "\u{223C}" | "\u{2245}" | "\u{226A}" | "\u{226B}"
    )
}

fn linear(n: &XmlNode) -> String {
    match n.name.as_str() {
        "mi" | "mn" | "mtext" | "ms" => n.text.trim().to_string(),
        "mo" => {
            let op = n.text.trim();
            match op {
                "\u{2061}" => " ".into(),
                "\u{2062}" | "\u{2063}" | "\u{2064}" => String::new(),
                "," | ";" => format!("{op} "),
                o => o.to_string(),
            }
        }
        "mspace" => " ".into(),
        "mphantom" | "none" | "mprescripts" | "annotation" | "annotation-xml" => String::new(),
        "semantics" => n.children.first().map(linear).unwrap_or_default(),
        "mfrac" => {
            let (a, b) = (nth(n, 0), nth(n, 1));
            if n.attr("linethickness").is_some_and(|t| t == "0" || t == "0px") {
                format!("({a} over {b})")
            } else {
                format!("{}/{}", group(&a), group(&b))
            }
        }
        "msup" => format!("{}{}", nth(n, 0), sup(&nth(n, 1))),
        "msub" => format!("{}{}", nth(n, 0), sub(&nth(n, 1))),
        "msubsup" => format!("{}{}{}", nth(n, 0), sub(&nth(n, 1)), sup(&nth(n, 2))),
        "msqrt" => {
            format!("\u{221A}{}", group(row(&n.children).trim()))
        }
        "mroot" => {
            let (base, index) = (nth(n, 0), nth(n, 1));
            match index.trim() {
                "3" => format!("\u{221B}{}", group(&base)),
                "4" => format!("\u{221C}{}", group(&base)),
                i => format!("{}\u{221A}{}", sup_chars(i).unwrap_or_else(|| format!("({i})")), group(&base)),
            }
        }
        "munder" | "mover" | "munderover" => {
            let base = nth(n, 0);
            let is_accent = n.attr("accent") == Some("true") || n.attr("accentunder") == Some("true");
            match n.name.as_str() {
                "munder" => {
                    let under = nth(n, 1);
                    if is_accent && under.trim() == "_" { format!("{}\u{0332}", base) } else { format!("{base}{}", sub(&under)) }
                }
                "mover" => {
                    let over = nth(n, 1);
                    if is_accent || matches!(over.trim(), "^" | "~" | "\u{00AF}" | "\u{02D9}" | "\u{00A8}" | "\u{2192}") {
                        combine_accent(&base, over.trim())
                    } else {
                        format!("{base}{}", sup(&over))
                    }
                }
                _ => format!("{base}{}{}", sub(&nth(n, 1)), sup(&nth(n, 2))),
            }
        }
        "mmultiscripts" => {
            // base (sub sup)* <mprescripts/> (sub sup)*
            let mut post = String::new();
            let mut pre = String::new();
            let mut in_pre = false;
            let rest: Vec<&XmlNode> = kids(n).skip(1).collect();
            let mut i = 0;
            while i < rest.len() {
                if rest[i].name == "mprescripts" {
                    in_pre = true;
                    i += 1;
                    continue;
                }
                let s = linear(rest[i]);
                let t = rest.get(i + 1).filter(|x| x.name != "mprescripts").map(|x| linear(x)).unwrap_or_default();
                let piece = format!("{}{}", if s.is_empty() { String::new() } else { sub(&s) }, if t.is_empty() { String::new() } else { sup(&t) });
                if in_pre { pre.push_str(&piece) } else { post.push_str(&piece) }
                i += 2;
            }
            format!("{pre}{}{post}", nth(n, 0))
        }
        "mtable" => {
            let rows: Vec<String> = kids(n)
                .filter(|r| r.name == "mtr" || r.name == "mlabeledtr")
                .map(|r| kids(r).filter(|c| c.name == "mtd").map(|c| linear(c).trim().to_string()).collect::<Vec<_>>().join(", "))
                .collect();
            if rows.len() == 1 { format!("[{}]", rows[0]) } else { format!("[{}]", rows.join("; ")) }
        }
        "mfenced" => {
            let open = n.attr("open").unwrap_or("(");
            let close = n.attr("close").unwrap_or(")");
            let sep = n.attr("separators").unwrap_or(",");
            let items: Vec<String> = kids(n).map(linear).collect();
            format!("{open}{}{close}", items.join(&format!("{} ", sep.trim())))
        }
        "menclose" => {
            format!("[{}]", row(&n.children).trim())
        }
        _ => row(&n.children),
    }
}

/// A row of MathML elements: binary and relation operators spaced, a sign
/// at the start (or after another operator) kept against its operand.
fn row(nodes: &[XmlNode]) -> String {
    let mut out = String::new();
    let mut prev: Option<&XmlNode> = None;
    for n in nodes {
        let piece = linear(n);
        if n.name == "mo" && spaced(n.text.trim()) {
            let unary = match prev {
                None => true,
                Some(p) => p.name == "mo" && !matches!(p.text.trim(), ")" | "]" | "}" | "|" | "\u{232A}" | "\u{27E9}"),
            };
            if unary { out.push_str(piece.trim()) } else { out.push_str(&format!(" {} ", piece.trim())) }
        } else {
            out.push_str(&piece);
        }
        // A big operator (sum, integral) is followed by its operand.
        if matches!(n.name.as_str(), "munderover" | "munder" | "mover" | "msubsup" | "msub" | "msup")
            && n.children.first().is_some_and(|b| b.name == "mo" && is_large_op(b.text.trim()))
        {
            out.push(' ');
        }
        if !(n.name == "mo" && n.text.trim() == "\u{2062}") {
            prev = Some(n);
        }
    }
    out
}

fn is_large_op(op: &str) -> bool {
    op.chars().next().is_some_and(|c| matches!(c, '\u{2211}' | '\u{220F}' | '\u{2210}' | '\u{22C0}'..='\u{22C3}' | '\u{2A00}'..='\u{2A0C}' | '\u{222B}'..='\u{2233}'))
}

/// `s` in brackets unless it is a single number or identifier.
fn group(s: &str) -> String {
    let s = s.trim();
    let simple = !s.is_empty()
        && (s.chars().all(|c| c.is_ascii_digit() || c == '.')
            || s.chars().count() == 1
            || (s.chars().next().is_some_and(char::is_alphabetic) && s.chars().skip(1).all(|c| SUP.iter().chain(SUB.iter()).any(|(_, x)| *x == c)))
            || (s.starts_with('(') && s.ends_with(')') && balanced_outer(s)));
    if simple { s.to_string() } else { format!("({s})") }
}

/// Whether the opening bracket at the start of `s` closes at its very end.
fn balanced_outer(s: &str) -> bool {
    let mut depth = 0i32;
    let n = s.chars().count();
    for (i, c) in s.chars().enumerate() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i + 1 < n {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

const SUP: [(char, char); 15] = [
    ('0', '⁰'), ('1', '¹'), ('2', '²'), ('3', '³'), ('4', '⁴'), ('5', '⁵'), ('6', '⁶'), ('7', '⁷'),
    ('8', '⁸'), ('9', '⁹'), ('+', '⁺'), ('-', '⁻'), ('\u{2212}', '⁻'), ('n', 'ⁿ'), ('i', 'ⁱ'),
];
const SUB: [(char, char); 13] = [
    ('0', '₀'), ('1', '₁'), ('2', '₂'), ('3', '₃'), ('4', '₄'), ('5', '₅'), ('6', '₆'), ('7', '₇'),
    ('8', '₈'), ('9', '₉'), ('+', '₊'), ('-', '₋'), ('\u{2212}', '₋'),
];

fn map_chars(s: &str, table: &[(char, char)]) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    s.chars().filter(|c| !c.is_whitespace()).map(|c| table.iter().find(|(a, _)| *a == c).map(|(_, b)| *b)).collect()
}

fn sup_chars(s: &str) -> Option<String> {
    map_chars(s, &SUP)
}

fn sup(s: &str) -> String {
    if s.trim().is_empty() {
        return String::new();
    }
    sup_chars(s).unwrap_or_else(|| format!("^{}", group(s)))
}

fn sub(s: &str) -> String {
    if s.trim().is_empty() {
        return String::new();
    }
    map_chars(s, &SUB).unwrap_or_else(|| format!("_{}", group(s)))
}

/// An accent over `base`: a combining character after a one-letter base,
/// else spelled out.
fn combine_accent(base: &str, accent: &str) -> String {
    let combining = match accent {
        "^" | "\u{02C6}" | "\u{0302}" => Some('\u{0302}'),
        "~" | "\u{02DC}" | "\u{0303}" => Some('\u{0303}'),
        "\u{00AF}" | "\u{0304}" | "\u{0305}" | "\u{203E}" => Some('\u{0305}'),
        "\u{02D9}" | "\u{0307}" | "." => Some('\u{0307}'),
        "\u{00A8}" | "\u{0308}" => Some('\u{0308}'),
        "\u{2192}" | "\u{20D7}" => Some('\u{20D7}'),
        "\u{02C7}" | "\u{030C}" => Some('\u{030C}'),
        _ => None,
    };
    let b = base.trim();
    match combining {
        Some(c) if b.chars().count() == 1 => format!("{b}{c}"),
        Some(c) => format!("({b}){c}"),
        None => format!("{b}^{}", group(accent)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn omml(inner: &str) -> String {
        let xml = format!("<m:oMath xmlns:m=\"m\">{inner}</m:oMath>");
        omml_to_mathml(&crate::xmltree::parse(xml.as_bytes()).unwrap())
    }

    fn r(t: &str) -> String {
        format!("<m:r><m:t>{t}</m:t></m:r>")
    }

    #[test]
    fn quadratic_formula() {
        let x = omml(&format!(
            "{}<m:f><m:num>{}<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e><m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>{}</m:e></m:rad></m:num><m:den>{}</m:den></m:f>",
            r("x="),
            r("−b±"),
            r("b"),
            r("2"),
            r("−4ac"),
            r("2a")
        ));
        assert!(x.contains("<mfrac>") && x.contains("<msqrt>") && x.contains("<msup>"), "{x}");
        assert_eq!(mathml_to_linear(&x).unwrap(), "x = (−b ± √(b² − 4ac))/(2a)");
    }

    #[test]
    fn sum_and_integral() {
        let sum = omml(&format!(
            "<m:nary><m:naryPr><m:chr m:val=\"∑\"/><m:limLoc m:val=\"undOvr\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>",
            r("i=1"),
            r("n"),
            r("i")
        ));
        assert!(sum.contains("<munderover><mo>∑</mo>"), "{sum}");
        assert_eq!(mathml_to_linear(&sum).unwrap(), "∑_(i = 1)ⁿ i");
        let int = omml(&format!(
            "<m:nary><m:naryPr></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>",
            r("0"),
            r("1"),
            r("x dx")
        ));
        assert!(int.contains("<msubsup><mo>∫</mo>"), "{int}");
    }

    #[test]
    fn delimiters_functions_matrices() {
        let d = omml(&format!("<m:d><m:dPr><m:begChr m:val=\"[\"/><m:endChr m:val=\"]\"/></m:dPr><m:e>{}</m:e><m:e>{}</m:e></m:d>", r("a"), r("b")));
        assert_eq!(mathml_to_linear(&d).unwrap(), "[a|b]");
        let f = omml(&format!(
            "<m:func><m:fName><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>sin</m:t></m:r></m:fName><m:e>{}</m:e></m:func>",
            r("x")
        ));
        assert!(f.contains("<mi>sin</mi>"), "{f}");
        assert_eq!(mathml_to_linear(&f).unwrap(), "sin x");
        let m = omml(&format!("<m:m><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr></m:m>", r("1"), r("0"), r("0"), r("1")));
        assert_eq!(mathml_to_linear(&m).unwrap(), "[1, 0; 0, 1]");
    }

    #[test]
    fn accents_and_roots() {
        let a = omml(&format!("<m:acc><m:accPr><m:chr m:val=\"\u{0302}\"/></m:accPr><m:e>{}</m:e></m:acc>", r("x")));
        assert!(a.contains("<mover accent=\"true\">"), "{a}");
        assert_eq!(mathml_to_linear(&a).unwrap(), "x\u{0302}");
        let cube = omml(&format!("<m:rad><m:deg>{}</m:deg><m:e>{}</m:e></m:rad>", r("3"), r("8")));
        assert!(cube.contains("<mroot>"), "{cube}");
        assert_eq!(mathml_to_linear(&cube).unwrap(), "∛8");
    }

    #[test]
    fn from_latex() {
        let m = latex_to_mathml(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", true).unwrap();
        assert!(is_display(&m), "{m}");
        assert!(m.contains("<mfrac>") && m.contains("<msqrt>"), "{m}");
        assert_eq!(mathml_to_linear(&m).unwrap(), "x = (−b ± √(b² − 4ac))/(2a)");
        assert_eq!(latex_of(&m).as_deref(), Some(r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"));
        let plain = latex_to_mathml("$x^2 + y^2 = z^2$", false).unwrap();
        assert_eq!(mathml_to_linear(&plain).unwrap(), "x² + y² = z²");
        assert!(latex_to_mathml(r"\frac{1}{", false).is_err());
        assert!(latex_to_mathml("  ", false).is_err());
    }

    #[test]
    fn to_omml_and_back() {
        for latex in [r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}", r"\hat{x} + \sqrt[3]{8} + \left( a \right)"] {
            let m = latex_to_mathml(latex, true).unwrap();
            let omml = mathml_to_omml(&m).unwrap();
            assert!(omml.starts_with("<m:oMathPara><m:oMath>"), "{omml}");
            if latex.starts_with(r"\sum") {
                assert!(omml.contains("</m:sup><m:e>"), "the sum's operand is inside it: {omml}");
            }
            let xml = format!("<m:oMathPara xmlns:m=\"m\">{}", &omml["<m:oMathPara>".len()..]);
            let back = omml_to_mathml(&crate::xmltree::parse(xml.as_bytes()).expect("well-formed OMML"));
            assert_eq!(mathml_to_linear(&back), mathml_to_linear(&m), "{latex}: {omml}");
        }
        let q = mathml_to_omml(&latex_to_mathml(r"\frac{1}{2}", false).unwrap()).unwrap();
        assert!(q.starts_with("<m:oMath><m:f>"), "{q}");
    }

    #[test]
    fn display_and_tokens() {
        let xml = "<m:oMathPara xmlns:m=\"m\"><m:oMath><m:r><m:t>E=mc</m:t></m:r><m:sSup><m:e/><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></m:oMathPara>";
        let ml = omml_to_mathml(&crate::xmltree::parse(xml.as_bytes()).unwrap());
        assert!(is_display(&ml));
        assert_eq!(tokens_to_mathml("3.14r", false), "<mn>3.14</mn><mi>r</mi>");
        assert!(mathml_to_linear("<p/>").is_none());
        assert!(mathml_to_linear("<math><mi>x</mi></math>").is_some());
    }
}

#[cfg(test)]
mod line_and_brace_tests {
    /// Checked against Word itself (it reads them as a bar, a bar, an accent and group characters).
    #[test]
    fn lines_and_braces_go_to_word_as_bars_and_group_characters() {
        let over = super::latex_to_mathml(r"\overline{AB}", false).unwrap();
        assert!(over.contains("\u{203E}</mo></mover>") && !over.contains("\u{332}"), "{over}");
        let omml = super::mathml_to_omml(&over).unwrap();
        assert!(omml.contains("<m:bar><m:barPr><m:pos m:val=\"top\"/>"), "{omml}");
        let under = super::mathml_to_omml(&super::latex_to_mathml(r"\underline{AB}", false).unwrap()).unwrap();
        assert!(under.contains("<m:bar><m:barPr><m:pos m:val=\"bot\"/>"), "{under}");
        let single = super::mathml_to_omml(&super::latex_to_mathml(r"\bar{x}", false).unwrap()).unwrap();
        assert!(single.contains("<m:acc>"), "{single}");
        let brace = super::mathml_to_omml(&super::latex_to_mathml(r"\overbrace{a+b}^{n}", false).unwrap()).unwrap();
        assert!(brace.contains("<m:groupChr>") && brace.contains("<m:limUpp>"), "{brace}");
    }
}

#[cfg(test)]
mod matrix_probe {
    #[test]
    #[ignore]
    fn show() {
        for l in [r"\begin{pmatrix} a & b \ c & d \end{pmatrix}", r"\sin x + \lim_{x\to0} \log y"] {
            let m = super::latex_to_mathml(l, true).unwrap();
            println!("{}\n  {}\n  {:?}", l, m.split("<annotation").next().unwrap(), super::mathml_to_omml(&m));
        }
    }
}
