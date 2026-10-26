//! Word's linear format (UnicodeMath) read into MathML, so an equation can be typed the way it is
//! typed in Word: `x=(-b±√(b^2-4ac))/2a`, `∑_(i=1)^n▒i`, `\alpha+\beta`, `■(a&b@c&d)`.
//!
//! This is the part of UnicodeMath that [`crate::unicodemath`] writes and that people type: letters,
//! numbers and symbols, `\name` for a symbol, `"text"`, fractions with `/`, scripts `_` and `^`,
//! roots `√` `∛` `∜`, sums and integrals with `▒` for what they apply to, matrices `■(...)` with `&`
//! between cells and `@` between rows, a line over or under `¯` `▁`, a box `▭`, a brace `⏞` `⏟` with a
//! label `┴` `┬`, accents, and the function names (`sin`, `lim`...).

const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

const FUNCTIONS: [&str; 30] = [
    "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "coth", "sin", "cos", "tan", "cot", "sec", "csc", "log", "ln", "lim", "max", "min",
    "exp", "det", "gcd", "arg", "dim", "ker", "deg", "hom", "inf", "sup", "Pr", "mod",
];

/// `\name` symbols.
const NAMES: [(&str, &str); 60] = [
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("zeta", "ζ"), ("eta", "η"), ("theta", "θ"),
    ("iota", "ι"), ("kappa", "κ"), ("lambda", "λ"), ("mu", "μ"), ("nu", "ν"), ("xi", "ξ"), ("pi", "π"), ("rho", "ρ"), ("sigma", "σ"),
    ("tau", "τ"), ("upsilon", "υ"), ("phi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"), ("Gamma", "Γ"), ("Delta", "Δ"),
    ("Theta", "Θ"), ("Lambda", "Λ"), ("Xi", "Ξ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Phi", "Φ"), ("Psi", "Ψ"), ("Omega", "Ω"),
    ("pm", "±"), ("mp", "∓"), ("times", "×"), ("div", "÷"), ("cdot", "⋅"), ("leq", "≤"), ("le", "≤"), ("geq", "≥"), ("ge", "≥"),
    ("neq", "≠"), ("ne", "≠"), ("approx", "≈"), ("equiv", "≡"), ("infty", "∞"), ("partial", "∂"), ("nabla", "∇"), ("in", "∈"),
    ("notin", "∉"), ("subset", "⊂"), ("cup", "∪"), ("cap", "∩"), ("rightarrow", "→"), ("to", "→"), ("Rightarrow", "⇒"),
    ("leftrightarrow", "↔"), ("forall", "∀"), ("exists", "∃"),
];

/// Symbols that are variables or constants rather than operators.
fn is_symbol_letter(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '\u{221E}' | '\u{2202}' | '\u{2205}' | '\u{2207}' | '\u{210F}' | '\u{2113}')
}

fn is_large_op(c: char) -> bool {
    matches!(c, '\u{2211}' | '\u{220F}' | '\u{2210}' | '\u{22C0}'..='\u{22C3}' | '\u{2A00}'..='\u{2A0C}' | '\u{222B}'..='\u{2233}')
}

fn is_integral(c: char) -> bool {
    matches!(c, '\u{222B}'..='\u{2233}' | '\u{2A0C}')
}

fn is_relation(c: char) -> bool {
    matches!(
        c,
        '=' | '<' | '>' | '\u{2260}' | '\u{2264}' | '\u{2265}' | '\u{2248}' | '\u{2261}' | '\u{2208}' | '\u{2209}' | '\u{2282}' | '\u{2286}'
            | '\u{2192}' | '\u{21D2}' | '\u{21D4}' | '\u{2194}' | '\u{221D}' | '\u{223C}' | '\u{2245}' | '\u{226A}' | '\u{226B}'
    )
}

fn open_close(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '\u{27E8}' => Some('\u{27E9}'),
        _ => None,
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// One piece of the equation: its MathML, and (for a bracketed group) what was inside, which a
/// fraction or a script uses instead of the brackets.
struct Item {
    ml: String,
    inner: Option<String>,
}

impl Item {
    fn plain(ml: String) -> Item {
        Item { ml, inner: None }
    }

    /// As one element, without the brackets of a group.
    fn unit(&self) -> String {
        match &self.inner {
            Some(inner) => format!("<mrow>{inner}</mrow>"),
            None => self.ml.clone(),
        }
    }
}

fn units(items: &[Item]) -> String {
    match items {
        [one] => one.unit(),
        _ => format!("<mrow>{}</mrow>", items.iter().map(|i| i.ml.as_str()).collect::<String>()),
    }
}

struct Parser {
    c: Vec<char>,
    i: usize,
}

type R<T> = Result<T, String>;

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, ch: char) -> R<()> {
        if self.eat(ch) {
            Ok(())
        } else {
            Err(format!("a closing {ch} is missing"))
        }
    }

    /// What starts a piece that has operands of its own, rather than being an operator.
    fn starts_atom(&self) -> bool {
        match self.peek() {
            Some(c) => {
                c.is_ascii_digit()
                    || is_symbol_letter(c)
                    || open_close(c).is_some()
                    || is_large_op(c)
                    || matches!(c, '\\' | '"' | '\u{221A}' | '\u{221B}' | '\u{221C}' | '\u{25A0}' | '\u{25AD}' | '\u{00AF}' | '\u{2581}' | '\u{23DE}' | '\u{23DF}')
            }
            None => false,
        }
    }

    /// Items up to one of `stops` (not consumed) or the end.
    fn expr(&mut self, stops: &[char]) -> R<String> {
        let mut out = String::new();
        loop {
            self.skip_space();
            let Some(ch) = self.peek() else { break };
            if stops.contains(&ch) {
                break;
            }
            if matches!(ch, ')' | ']' | '}' | '\u{27E9}') {
                return Err(format!("a closing {ch} has no opening one"));
            }
            if self.starts_atom() {
                out.push_str(&self.fraction()?);
            } else {
                self.i += 1;
                out.push_str(&operator(ch));
            }
        }
        Ok(out)
    }

    /// The same, for what a sum or integral applies to: it ends at an equals sign or the like.
    fn operand(&mut self, stops: &[char]) -> R<String> {
        let mut out = String::new();
        loop {
            self.skip_space();
            let Some(ch) = self.peek() else { break };
            if stops.contains(&ch) || is_relation(ch) || matches!(ch, ')' | ']' | '}' | '\u{27E9}' | ',' | ';') {
                break;
            }
            if self.starts_atom() {
                out.push_str(&self.fraction()?);
            } else {
                self.i += 1;
                out.push_str(&operator(ch));
            }
        }
        Ok(out)
    }

    /// A run of pieces with no space or operator between, and any fractions it is the numerator or
    /// denominator of.
    fn fraction(&mut self) -> R<String> {
        let mut left = self.run()?;
        loop {
            let atop = match self.peek() {
                Some('/') => false,
                Some('\u{00A6}') => true,
                _ => break,
            };
            self.i += 1;
            if !self.starts_atom() {
                return Err("a fraction needs something after the /".into());
            }
            let right = self.run()?;
            let line = if atop { " linethickness=\"0\"" } else { "" };
            let ml = format!("<mfrac{line}>{}{}</mfrac>", units(&left), units(&right));
            left = vec![Item::plain(ml)];
        }
        Ok(left.iter().map(|i| i.ml.as_str()).collect())
    }

    fn run(&mut self) -> R<Vec<Item>> {
        let mut items = Vec::new();
        while self.starts_atom() {
            let atom = self.atom()?;
            items.push(self.postfix(atom)?);
        }
        if items.is_empty() {
            return Err("something is missing".into());
        }
        Ok(items)
    }

    fn atom(&mut self) -> R<Item> {
        let ch = self.peek().ok_or("the equation ends too soon")?;
        if ch.is_ascii_digit() {
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                self.i += 1;
            }
            let n: String = self.c[start..self.i].iter().collect();
            return Ok(Item::plain(format!("<mn>{n}</mn>")));
        }
        if let Some(close) = open_close(ch) {
            self.i += 1;
            let inner = self.expr(&[close])?;
            self.expect(close)?;
            let ml = format!("<mrow><mo>{}</mo>{inner}<mo>{close}</mo></mrow>", esc(&ch.to_string()));
            return Ok(Item { ml, inner: Some(inner) });
        }
        if is_large_op(ch) {
            return self.nary(ch);
        }
        match ch {
            '\\' => {
                self.i += 1;
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.i += 1;
                }
                let name: String = self.c[start..self.i].iter().collect();
                let symbol = NAMES.iter().find(|(n, _)| *n == name).map(|(_, s)| *s).ok_or_else(|| format!("\\{name} is not known"))?;
                let c = symbol.chars().next().unwrap_or(' ');
                Ok(Item::plain(if is_symbol_letter(c) { format!("<mi>{symbol}</mi>") } else { format!("<mo>{symbol}</mo>") }))
            }
            '"' => {
                self.i += 1;
                let start = self.i;
                while self.peek().is_some_and(|c| c != '"') {
                    self.i += 1;
                }
                let text: String = self.c[start..self.i].iter().collect();
                self.expect('"')?;
                Ok(Item::plain(format!("<mtext>{}</mtext>", esc(&text))))
            }
            '\u{221A}' | '\u{221B}' | '\u{221C}' => {
                self.i += 1;
                let (body, index) = if self.eat('(') {
                    let first = self.expr(&[')', '&'])?;
                    if ch == '\u{221A}' && self.eat('&') {
                        let base = self.expr(&[')'])?;
                        self.expect(')')?;
                        (base, Some(first))
                    } else {
                        self.expect(')')?;
                        (first, None)
                    }
                } else {
                    let atom = self.atom()?;
                    (atom.unit(), None)
                };
                let index = match ch {
                    '\u{221B}' => Some("<mn>3</mn>".to_string()),
                    '\u{221C}' => Some("<mn>4</mn>".to_string()),
                    _ => index.map(|i| format!("<mrow>{i}</mrow>")),
                };
                Ok(Item::plain(match index {
                    Some(i) => format!("<mroot><mrow>{body}</mrow>{i}</mroot>"),
                    None => format!("<msqrt>{body}</msqrt>"),
                }))
            }
            '\u{25A0}' => {
                self.i += 1;
                self.expect('(')?;
                let mut rows = String::new();
                let mut cells = String::new();
                loop {
                    let cell = self.expr(&[')', '&', '@'])?;
                    cells.push_str(&format!("<mtd><mrow>{cell}</mrow></mtd>"));
                    match self.peek() {
                        Some('&') => self.i += 1,
                        Some('@') => {
                            self.i += 1;
                            rows.push_str(&format!("<mtr>{cells}</mtr>"));
                            cells.clear();
                        }
                        _ => break,
                    }
                }
                self.expect(')')?;
                rows.push_str(&format!("<mtr>{cells}</mtr>"));
                Ok(Item::plain(format!("<mtable>{rows}</mtable>")))
            }
            '\u{25AD}' => {
                self.i += 1;
                let operand = self.operand_of_prefix()?;
                Ok(Item::plain(format!("<menclose notation=\"box\">{operand}</menclose>")))
            }
            '\u{00AF}' => {
                self.i += 1;
                let operand = self.operand_of_prefix()?;
                Ok(Item::plain(format!("<mover accent=\"true\">{operand}<mo stretchy=\"true\">\u{203E}</mo></mover>")))
            }
            '\u{2581}' => {
                self.i += 1;
                let operand = self.operand_of_prefix()?;
                Ok(Item::plain(format!("<munder accentunder=\"true\">{operand}<mo stretchy=\"true\">\u{0332}</mo></munder>")))
            }
            '\u{23DE}' | '\u{23DF}' => {
                self.i += 1;
                let operand = self.operand_of_prefix()?;
                Ok(Item::plain(if ch == '\u{23DE}' {
                    format!("<mover accent=\"true\">{operand}<mo>\u{23DE}</mo></mover>")
                } else {
                    format!("<munder accentunder=\"true\">{operand}<mo>\u{23DF}</mo></munder>")
                }))
            }
            _ => {
                // A letter: a function name, or one variable.
                let at_word_start = self.i == 0 || !self.c[self.i - 1].is_alphabetic();
                if at_word_start {
                    let rest: String = self.c[self.i..].iter().take(8).collect();
                    if let Some(name) = FUNCTIONS.iter().filter(|f| rest.starts_with(**f)).max_by_key(|f| f.len()) {
                        self.i += name.chars().count();
                        return Ok(Item::plain(format!("<mi>{name}</mi>")));
                    }
                }
                self.i += 1;
                Ok(Item::plain(format!("<mi>{}</mi>", esc(&ch.to_string()))))
            }
        }
    }

    /// What a prefix mark (box, line, brace) applies to: a bracketed group, or the next piece.
    fn operand_of_prefix(&mut self) -> R<String> {
        if !self.starts_atom() {
            return Err("a mark needs something after it".into());
        }
        // Bracketed, or the whole run of letters and digits after it (¯AB is a line over both).
        self.script_operand()
    }

    /// A sum, product or integral, with its limits and (after `▒`) what it applies to.
    fn nary(&mut self, op: char) -> R<Item> {
        self.i += 1;
        let (mut sub, mut sup) = (None, None);
        loop {
            match self.peek() {
                Some('_') if sub.is_none() => {
                    self.i += 1;
                    sub = Some(self.script_operand()?);
                }
                Some('^') if sup.is_none() => {
                    self.i += 1;
                    sup = Some(self.script_operand()?);
                }
                _ => break,
            }
        }
        let side = is_integral(op);
        let o = format!("<mo>{op}</mo>");
        let head = match (sub, sup) {
            (Some(b), Some(t)) => format!("<{0}>{o}{b}{t}</{0}>", if side { "msubsup" } else { "munderover" }),
            (Some(b), None) => format!("<{0}>{o}{b}</{0}>", if side { "msub" } else { "munder" }),
            (None, Some(t)) => format!("<{0}>{o}{t}</{0}>", if side { "msup" } else { "mover" }),
            (None, None) => o,
        };
        let operand = if self.eat('\u{2592}') { self.operand(&[])? } else { String::new() };
        Ok(Item::plain(if operand.is_empty() { head } else { format!("<mrow>{head}<mrow>{operand}</mrow></mrow>") }))
    }

    /// Scripts, limits and accents after a piece.
    fn postfix(&mut self, base: Item) -> R<Item> {
        let mut item = base;
        let (mut sub, mut sup) = (None, None);
        loop {
            match self.peek() {
                Some('_') if sub.is_none() => {
                    self.i += 1;
                    sub = Some(self.script_operand()?);
                }
                Some('^') if sup.is_none() => {
                    self.i += 1;
                    sup = Some(self.script_operand()?);
                }
                Some('\'') | Some('\u{2032}') if sup.is_none() => {
                    self.i += 1;
                    sup = Some("<mo>\u{2032}</mo>".to_string());
                }
                Some('\u{2534}') | Some('\u{252C}') => {
                    let over = self.peek() == Some('\u{2534}');
                    self.i += 1;
                    let label = self.script_operand()?;
                    let b = item.unit();
                    item = Item::plain(if over { format!("<mover>{b}{label}</mover>") } else { format!("<munder>{b}{label}</munder>") });
                }
                Some(c) if ('\u{0300}'..='\u{036F}').contains(&c) && c != '\u{0332}' => {
                    self.i += 1;
                    let mark = if c == '\u{0305}' || c == '\u{0304}' { '\u{203E}' } else { c };
                    item = Item::plain(format!("<mover accent=\"true\">{}<mo stretchy=\"true\">{mark}</mo></mover>", item.unit()));
                }
                _ => break,
            }
        }
        // The base of a script keeps its brackets: (a/b)^2 is the bracketed fraction squared.
        let b = item.ml.clone();
        Ok(match (sub, sup) {
            (Some(s), Some(p)) => Item::plain(format!("<msubsup>{b}{s}{p}</msubsup>")),
            (Some(s), None) => Item::plain(format!("<msub>{b}{s}</msub>")),
            (None, Some(p)) => Item::plain(format!("<msup>{b}{p}</msup>")),
            (None, None) => item,
        })
    }

    /// The operand of a script: a bracketed group, or the letters and digits that follow.
    fn script_operand(&mut self) -> R<String> {
        if self.peek().is_some_and(|c| open_close(c).is_some()) {
            let atom = self.atom()?;
            return Ok(atom.unit());
        }
        let mut out = String::new();
        // A sign in front (x^-1).
        if let Some(c @ ('-' | '+' | '\u{2212}')) = self.peek() {
            self.i += 1;
            out.push_str(&operator(c));
        }
        let mut count = 0;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                let start = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                    self.i += 1;
                }
                let n: String = self.c[start..self.i].iter().collect();
                out.push_str(&format!("<mn>{n}</mn>"));
            } else if is_symbol_letter(c) {
                self.i += 1;
                out.push_str(&format!("<mi>{}</mi>", esc(&c.to_string())));
            } else if c == '\\' {
                out.push_str(&self.atom()?.ml);
            } else {
                break;
            }
            count += 1;
        }
        if count == 0 {
            return Err("a script needs something after the _ or ^".into());
        }
        Ok(format!("<mrow>{out}</mrow>"))
    }
}

fn operator(c: char) -> String {
    let shown = match c {
        '-' => '\u{2212}',
        '*' => '\u{2217}',
        other => other,
    };
    format!("<mo>{}</mo>", esc(&shown.to_string()))
}

/// MathML for linear (UnicodeMath) `text`, or why it can't be made. The text is kept in an
/// annotation so the equation can be edited again as it was typed.
pub fn unicodemath_to_mathml(text: &str, display: bool) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("the equation is empty".into());
    }
    let mut p = Parser { c: text.chars().collect(), i: 0 };
    let body = p.expr(&[])?;
    let display = if display { " display=\"block\"" } else { "" };
    let mathml = format!(
        "<math xmlns=\"{MATHML_NS}\"{display}><semantics><mrow>{body}</mrow><annotation encoding=\"application/x-unicodemath\">{}</annotation></semantics></math>",
        esc(text)
    );
    if crate::xmltree::parse(mathml.as_bytes()).is_err() {
        return Err("the equation could not be converted".into());
    }
    Ok(mathml)
}

/// The linear text an equation was typed as, when its MathML keeps it.
pub fn unicodemath_of(mathml: &str) -> Option<String> {
    let root = crate::xmltree::parse(mathml.as_bytes()).ok()?;
    fn find(n: &crate::xmltree::XmlNode) -> Option<String> {
        if n.name == "annotation" && n.attr("encoding") == Some("application/x-unicodemath") {
            return Some(n.text.clone());
        }
        n.children.iter().find_map(find)
    }
    find(&root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linear_of(mathml: &str) -> String {
        crate::math::mathml_to_linear(mathml).unwrap()
    }

    #[test]
    fn linear_text_reads_as_the_same_equation_as_latex() {
        // (what is typed in Word, the LaTeX of the same equation)
        for (um, latex) in [
            ("x=(-b±√(b^2-4ac))/2a", r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}"),
            ("∑_(i=1)^n▒i=(n(n+1))/2", r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}"),
            ("∫_0^1▒x^2 dx=1/3", r"\int_0^1 x^2\,dx = \frac13"),
            ("∛(x+1)", r"\sqrt[3]{x+1}"),
            ("(a/b)^2≤α_1+β_ij", r"\left( \frac{a}{b} \right)^2 \leq \alpha_1 + \beta_{ij}"),
            ("\\alpha+\\beta", r"\alpha+\beta"),
            ("sin x", r"\sin x"),
            ("x^2+y^2=z^2", "x^2+y^2=z^2"),
        ] {
            let from_linear = unicodemath_to_mathml(um, false).unwrap_or_else(|e| panic!("{um}: {e}"));
            let from_latex = crate::math::latex_to_mathml(latex, false).unwrap();
            assert_eq!(linear_of(&from_linear).replace(' ', ""), linear_of(&from_latex).replace(' ', ""), "{um}");
        }
    }

    #[test]
    fn a_matrix_and_a_root_with_an_index() {
        let m = unicodemath_to_mathml("(■(a&b@c&d))", true).unwrap();
        assert!(m.contains("<mtable><mtr><mtd><mrow><mi>a</mi></mrow></mtd><mtd><mrow><mi>b</mi></mrow></mtd></mtr><mtr>"), "{m}");
        assert!(m.contains("display=\"block\""));
        let r = unicodemath_to_mathml("√(n&x)", false).unwrap();
        assert!(r.contains("<mroot>"), "{r}");
    }

    #[test]
    fn typed_text_is_kept_and_mistakes_are_explained() {
        let m = unicodemath_to_mathml("a/b", false).unwrap();
        assert_eq!(unicodemath_of(&m).as_deref(), Some("a/b"));
        assert!(unicodemath_to_mathml("(a+b", false).unwrap_err().contains("closing"));
        assert!(unicodemath_to_mathml("a+b)", false).is_err());
        assert!(unicodemath_to_mathml("x^", false).is_err());
        assert!(unicodemath_to_mathml("\\nonsense", false).unwrap_err().contains("not known"));
        assert!(unicodemath_to_mathml("   ", false).is_err());
    }

    #[test]
    fn what_is_written_reads_back() {
        // The linear text ScanMaster writes for these is read back as the same equation.
        for latex in [r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}", r"\sqrt[3]{x+1}", r"x_i^2 + \alpha", r"\overline{AB}", r"\begin{pmatrix} a & b \end{pmatrix}"] {
            let original = crate::math::latex_to_mathml(latex, false).unwrap();
            let text = crate::unicodemath::mathml_to_unicodemath(&original).unwrap();
            let back = unicodemath_to_mathml(&text, false).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(linear_of(&back).replace(' ', ""), linear_of(&original).replace(' ', ""), "{text}");
        }
    }
}
