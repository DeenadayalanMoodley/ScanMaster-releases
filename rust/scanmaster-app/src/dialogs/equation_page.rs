//! Insert > Explore Equation: the equation is handed to the screen reader.
//!
//! The equation's MathML goes into a small web page (a heading, a few lines of instructions, the equation as a
//! real `<math>` element, and below it how MathCAT speaks it and its braille), which opens in the default browser.
//! A screen reader that reads MathML there (NVDA with MathCAT, JAWS with its Math Viewer, Narrator in Edge) explores it with
//! its own commands, its own speech and its own braille, in the way its user already knows, instead of a tree
//! made here (which was not how a screen reader moves through an equation, and confused its users).
//!
//! The MathML comes from imported documents, so it is never passed on as it is: it is read into a tree and written
//! out again with only MathML elements and attributes from a short list, and every piece of text escaped. The page
//! has no script, loads nothing from the internet (its content security policy forbids it) and is a file in the
//! temporary folder that is removed again.

use std::path::PathBuf;

use scanmaster_core::xmltree::{self, XmlNode};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;

use super::framework;

/// How deep and how large an equation is taken: no real equation comes near either.
const MAX_DEPTH: usize = 40;
const MAX_ELEMENTS: usize = 5000;

/// The elements that hold text.
const TOKENS: &[&str] = &["mi", "mn", "mo", "ms", "mtext"];
/// The other elements the page keeps; every other element is replaced by what is inside it.
const CONTAINERS: &[&str] = &[
    "mrow", "mfrac", "msqrt", "mroot", "mstyle", "mpadded", "mphantom", "msub", "msup", "msubsup", "munder", "mover", "munderover", "mmultiscripts",
    "mprescripts", "none", "mtable", "mtr", "mtd", "mspace", "merror",
];
/// The attributes that are kept (with a plain value): they only say how the equation looks or is read.
const ATTRIBUTES: &[&str] = &[
    "mathvariant", "displaystyle", "scriptlevel", "fence", "separator", "stretchy", "symmetric", "largeop", "movablelimits", "accent", "accentunder",
    "lspace", "rspace", "minsize", "maxsize", "linethickness", "columnspan", "rowspan", "dir", "form", "width", "height", "depth", "voffset",
];

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
}

/// A value of a kept attribute: short and made of letters, digits and a few signs (`bold-italic`, `0.5ex`, `thin`).
fn plain_value(value: &str) -> bool {
    !value.is_empty() && value.len() <= 40 && value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '-' | '%' | ','))
}

struct Writer {
    out: String,
    elements: usize,
}

impl Writer {
    fn open(&mut self, name: &str, node: &XmlNode) {
        self.out.push('<');
        self.out.push_str(name);
        for (key, value) in &node.attrs {
            let key = local(key);
            if ATTRIBUTES.contains(&key) && plain_value(value) {
                self.out.push(' ');
                self.out.push_str(key);
                self.out.push_str("=\"");
                escape(value, &mut self.out);
                self.out.push('"');
            }
        }
        self.out.push('>');
    }

    fn close(&mut self, name: &str) {
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push('>');
    }

    fn token(&mut self, name: &str, text: &str) {
        self.out.push('<');
        self.out.push_str(name);
        self.out.push('>');
        escape(text.trim(), &mut self.out);
        self.close(name);
    }

    fn children(&mut self, node: &XmlNode, depth: usize) {
        for child in &node.children {
            self.node(child, depth + 1);
        }
    }

    fn node(&mut self, node: &XmlNode, depth: usize) {
        self.elements += 1;
        if depth > MAX_DEPTH || self.elements > MAX_ELEMENTS {
            return;
        }
        let name = local(&node.name);
        match name {
            _ if TOKENS.contains(&name) => {
                self.open(name, node);
                escape(node.text.trim(), &mut self.out);
                self.close(name);
            }
            "annotation" | "annotation-xml" => {}
            // Only what the equation says, not its other forms.
            "semantics" => {
                if let Some(first) = node.children.iter().find(|c| !matches!(local(&c.name), "annotation" | "annotation-xml")) {
                    self.node(first, depth + 1);
                }
            }
            // Browsers do not draw the fences of an `mfenced`: write them out as the text they stand for.
            "mfenced" => {
                let open = node.attr("open").unwrap_or("(");
                let close = node.attr("close").unwrap_or(")");
                let separators: Vec<char> = node.attr("separators").unwrap_or(",").chars().filter(|c| !c.is_whitespace()).collect();
                self.out.push_str("<mrow>");
                if !open.is_empty() {
                    self.token("mo", open);
                }
                for (i, child) in node.children.iter().enumerate() {
                    if i > 0 {
                        if let Some(sep) = separators.get(i - 1).or(separators.last()) {
                            self.token("mo", &sep.to_string());
                        }
                    }
                    self.node(child, depth + 1);
                }
                if !close.is_empty() {
                    self.token("mo", close);
                }
                self.out.push_str("</mrow>");
            }
            _ if CONTAINERS.contains(&name) => {
                self.open(name, node);
                if name != "mspace" {
                    self.children(node, depth);
                }
                self.close(name);
            }
            // Anything else (an element that is not MathML, a script, a link) is dropped; what is inside it stays.
            _ => {
                self.out.push_str("<mrow>");
                self.children(node, depth);
                self.out.push_str("</mrow>");
            }
        }
    }
}

/// `mathml` as a `<math>` element that holds only what the allowed list lets through.
pub(crate) fn clean_mathml(mathml: &str) -> Result<String, String> {
    let root = xmltree::parse(mathml.as_bytes()).map_err(|e| format!("the equation could not be read: {e}"))?;
    if local(&root.name) != "math" {
        return Err("it is not an equation".into());
    }
    let mut w = Writer { out: String::from("<math display=\"block\">"), elements: 0 };
    w.children(&root, 0);
    w.out.push_str("</math>");
    Ok(w.out)
}

/// The whole page for an equation; `spoken` and `braille` are how MathCAT says and brailles it (empty when it could not).
pub(crate) fn page_html(mathml: &str, spoken: &str, braille: &str) -> Result<String, String> {
    let math = clean_mathml(mathml)?;
    let mut html = String::new();
    html.push_str(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>Equation - Scan Master</title>\n\
         <style>body{font-family:Segoe UI,Arial,sans-serif;font-size:1.2rem;line-height:1.5;margin:2rem auto;max-width:48rem;padding:0 1rem}\
         math{font-size:1.8rem}</style>\n</head>\n<body>\n<main>\n<h1>Equation</h1>\n\
         <p>This is the equation from your document. Your screen reader reads it with its own support for mathematics: \
         move to the equation and use its commands for exploring math, such as NVDA&rsquo;s math interaction, the JAWS Math Viewer, or Narrator in Microsoft Edge. \
         Close this tab when you are done and you are back in Scan Master.</p>\n<div>",
    );
    html.push_str(&math);
    html.push_str("</div>\n<h2>As text</h2>\n<p>For a screen reader that cannot read math on a web page.</p>\n");
    if !spoken.trim().is_empty() {
        html.push_str("<p>Spoken: ");
        escape(spoken.trim(), &mut html);
        html.push_str("</p>\n");
    }
    if !braille.trim().is_empty() {
        html.push_str("<p>Braille: ");
        escape(braille.trim(), &mut html);
        html.push_str("</p>\n");
    }
    html.push_str("</main>\n</body>\n</html>\n");
    Ok(html)
}

/// The folder the pages are written to.
fn pages_dir() -> PathBuf {
    std::env::temp_dir().join("ScanMaster-equation")
}

fn my_prefix() -> String {
    format!("equation-{}-", std::process::id())
}

/// Removes this run's pages, and pages of an earlier run that were left over (more than a day old).
pub(crate) fn clean_up(all_of_mine: bool) {
    let Ok(entries) = std::fs::read_dir(pages_dir()) else { return };
    let mine = my_prefix();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("equation-") || !name.ends_with(".html") {
            continue;
        }
        let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 24 * 3600);
        if (all_of_mine && name.starts_with(&mine)) || old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let _ = std::fs::remove_dir(pages_dir());
}

thread_local! {
    static PAGES_MADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Opens the equation `mathml` in the default browser, as a page the screen reader reads.
pub(crate) fn show_equation_page(owner: HWND, mathml: &str) {
    // MathCAT reads the cleaned equation too: it refuses a document's odd elements, which the page leaves out.
    let (spoken, braille) = clean_mathml(mathml).ok().and_then(|clean| crate::math_speech::speak_and_braille(&clean).ok()).unwrap_or_default();
    let html = match page_html(mathml, &spoken, &braille) {
        Ok(h) => h,
        Err(e) => {
            crate::announce_for_screen_reader(format!("The equation can't be shown: {e}"));
            return;
        }
    };
    clean_up(true);
    let n = PAGES_MADE.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    let dir = pages_dir();
    let path = dir.join(format!("{}{n}.html", my_prefix()));
    if std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, html)).is_err() {
        crate::announce_for_screen_reader("The equation page could not be written.".into());
        return;
    }
    // Test hook: write the page's path to a file instead of opening a browser.
    if let Ok(log) = std::env::var("SCANMASTER_TEST_EQUATION_LOG") {
        if !log.is_empty() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                let _ = writeln!(f, "{}", path.display());
            }
            return;
        }
    }
    let file = framework::to_wide(&path.to_string_lossy());
    let verb = framework::to_wide("open");
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            Some(owner),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        crate::announce_for_screen_reader("The equation could not be opened in a web browser.".into());
    } else {
        crate::announce_for_screen_reader("The equation is open in your web browser.".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUADRATIC: &str = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>x</mi><mo>=</mo><mfrac><mrow><mo>\u{2212}</mo><mi>b</mi><mo>\u{00B1}</mo><msqrt><msup><mi>b</mi><mn>2</mn></msup></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow></math>";

    #[test]
    fn the_equation_is_kept_as_math() {
        let page = page_html(QUADRATIC, "x equals", "braille").unwrap();
        assert!(page.contains("<math display=\"block\"><mrow><mi>x</mi><mo>=</mo><mfrac>"), "{page}");
        assert!(page.contains("<msqrt><msup><mi>b</mi><mn>2</mn></msup></msqrt>") && page.contains("<mo>\u{2212}</mo>"));
        assert!(page.contains("<h1>Equation</h1>") && page.contains("Spoken: x equals") && page.contains("Braille: braille"));
        assert!(page.contains("Content-Security-Policy") && page.contains("default-src 'none'"));
        assert!(!page.to_ascii_lowercase().contains("<script"));
    }

    #[test]
    fn nothing_that_runs_or_loads_gets_through() {
        let hostile = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" onload=\"alert(1)\" xmlns:x=\"http://www.w3.org/1999/xlink\">\
            <mi onclick=\"alert(2)\" style=\"background:url(http://evil/x)\" href=\"javascript:alert(3)\" mathvariant=\"bold\">x&lt;script&gt;alert(4)&lt;/script&gt;</mi>\
            <script>alert(5)</script><iframe src=\"http://evil/\"/><img src=\"http://evil/i.png\" onerror=\"alert(6)\"/>\
            <mtext mathvariant='\"&gt;&lt;script&gt;alert(7)&lt;/script&gt;'>a&amp;b</mtext>\
            <mo stretchy=\"true\" lspace=\"javascript:alert(8)\">+</mo>\
            <semantics><mrow><mn>1</mn></mrow><annotation-xml encoding=\"text/html\"><script>alert(9)</script></annotation-xml></semantics>\
            <maction actiontype=\"statusline\" xlink:href=\"http://evil/\"><mi>y</mi></maction></math>";
        let page = page_html(hostile, "", "").unwrap();
        let lower = page.to_ascii_lowercase();
        for bad in ["onload", "onclick", "onerror", "evil", "javascript", "<iframe", "<img", "<script", "style=\"background", "href=", "xlink"] {
            // The page's own style element and meta are the only places these could appear; none of them holds these words.
            assert!(!lower.contains(bad), "{bad} got through: {page}");
        }
        assert!(page.contains("<mtext>a&amp;b</mtext>"), "{page}");
        assert!(page.contains("<mo stretchy=\"true\">+</mo>"), "{page}");
        assert!(page.contains("<mi>y</mi>"), "what is inside an element that is dropped stays: {page}");
        assert!(page.contains("<mn>1</mn>") && !page.contains("annotation"));
    }

    #[test]
    fn mathcat_reads_the_cleaned_equation() {
        let clean = clean_mathml(QUADRATIC).unwrap();
        let (spoken, braille) = crate::math_speech::speak_and_braille(&clean).unwrap_or_default();
        assert!(spoken.starts_with("x is equal to") && !braille.is_empty(), "{spoken} / {braille}");
    }

    #[test]
    fn text_in_the_spoken_and_braille_lines_is_escaped() {
        let page = page_html(QUADRATIC, "<b>&", "\"><script>").unwrap();
        assert!(page.contains("Spoken: &lt;b&gt;&amp;") && page.contains("Braille: &quot;&gt;&lt;script&gt;"), "{page}");
        assert!(!page.contains("<script>") && !page.contains("<b>"));
    }

    #[test]
    fn fences_are_written_out_and_things_that_are_not_math_are_refused() {
        let page = clean_mathml("<math><mfenced open=\"[\" close=\"]\" separators=\";\"><mi>a</mi><mi>b</mi><mi>c</mi></mfenced></math>").unwrap();
        assert_eq!(page, "<math display=\"block\"><mrow><mo>[</mo><mi>a</mi><mo>;</mo><mi>b</mi><mo>;</mo><mi>c</mi><mo>]</mo></mrow></math>");
        assert!(clean_mathml("<html><body/></html>").is_err());
        assert!(clean_mathml("not xml <").is_err());
    }

    #[test]
    fn a_huge_or_deep_equation_is_cut_short() {
        let mut deep = String::from("<math>");
        for _ in 0..200 {
            deep.push_str("<mrow>");
        }
        deep.push_str("<mi>x</mi>");
        for _ in 0..200 {
            deep.push_str("</mrow>");
        }
        deep.push_str("</math>");
        let cleaned = clean_mathml(&deep).unwrap();
        assert!(cleaned.matches("<mrow>").count() <= MAX_DEPTH + 2 && cleaned.ends_with("</math>"));
        let wide = format!("<math>{}</math>", "<mi>x</mi>".repeat(20000));
        assert!(clean_mathml(&wide).unwrap().matches("<mi>").count() <= MAX_ELEMENTS);
    }

    #[test]
    fn pages_of_this_run_are_removed_and_other_files_stay() {
        let dir = pages_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let mine = dir.join(format!("{}1.html", my_prefix()));
        let other = dir.join("equation-1-1.html");
        let note = dir.join("notes.txt");
        for f in [&mine, &other, &note] {
            std::fs::write(f, "x").unwrap();
        }
        clean_up(true);
        assert!(!mine.exists());
        assert!(other.exists() && note.exists(), "another run's recent page and unrelated files stay");
        let _ = std::fs::remove_file(&other);
        let _ = std::fs::remove_file(&note);
        clean_up(true);
    }
}
