//! What may be written into HTML and EPUB output from document content that
//! can come from anywhere (a downloaded page, a book, an AI reply): links,
//! CSS values and equations. Each function accepts a known-safe form and
//! refuses the rest, rather than trying to list what is dangerous.

use crate::xmltree::{self, XmlNode};

/// `url` if it is safe to write as a link target: a fragment, a relative
/// address, or `http`, `https`, `mailto` or `tel`. Anything else (`javascript:`,
/// `data:`, `file:`, `vbscript:`, a network path, an application protocol) is
/// refused. Control characters and spaces inside the scheme are ignored the way
/// browsers ignore them, so `java<tab>script:` is still seen as `javascript:`.
pub fn safe_href(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let squeezed: String = url.chars().filter(|c| !c.is_control() && !c.is_whitespace()).collect();
    if squeezed.starts_with("\\\\") || squeezed.starts_with("//") {
        return None; // a network path
    }
    // A scheme is letters, digits, + - . up to a ':' that comes before any / ? #.
    let before_delimiter = squeezed.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((scheme, _)) = before_delimiter.split_once(':') {
        let scheme = scheme.to_ascii_lowercase();
        return matches!(scheme.as_str(), "http" | "https" | "mailto" | "tel").then(|| url.to_string());
    }
    // No scheme: a fragment or a relative address.
    Some(url.to_string())
}

/// A font name that is safe inside a CSS string: letters, digits, spaces, `-`, `_`, `.`.
pub fn css_font_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')).collect()
}

/// `value` if it is a plain CSS colour (`#rgb`, `#rrggbb[aa]`, a name, or
/// `rgb(...)`/`rgba(...)` of numbers); anything that could add a declaration or
/// close the rule is refused.
pub fn css_colour(value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() || v.len() > 64 {
        return None;
    }
    let hex = v.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 4 | 6 | 8) && h.chars().all(|c| c.is_ascii_hexdigit()));
    let name = v.chars().all(|c| c.is_ascii_alphabetic());
    let functional = (v.starts_with("rgb(") || v.starts_with("rgba(")) && v.ends_with(')')
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '(' | ')' | ',' | '.' | '%' | ' '));
    (hex || name || functional).then(|| v.to_string())
}

const MATHML_ELEMENTS: &[&str] = &[
    "math", "mi", "mn", "mo", "mtext", "mspace", "ms", "mrow", "mfrac", "msqrt", "mroot", "mstyle", "merror",
    "mpadded", "mphantom", "mfenced", "menclose", "msub", "msup", "msubsup", "munder", "mover", "munderover",
    "mmultiscripts", "mprescripts", "none", "mtable", "mtr", "mtd", "mlabeledtr", "semantics",
];

const MATHML_ATTRIBUTES: &[&str] = &[
    "xmlns", "display", "alttext", "dir", "mathvariant", "mathsize", "mathcolor", "mathbackground", "displaystyle",
    "scriptlevel", "fence", "separator", "stretchy", "symmetric", "lspace", "rspace", "largeop", "movablelimits",
    "accent", "accentunder", "linethickness", "columnalign", "rowalign", "columnspan", "rowspan", "notation", "open",
    "close", "separators", "form", "width", "height", "depth", "voffset", "minsize", "maxsize", "rowspacing",
    "columnspacing", "frame", "align", "numalign", "denomalign", "bevelled", "columnlines", "rowlines", "equalrows",
    "equalcolumns", "side", "lquote", "rquote",
];

const MAX_MATHML_DEPTH: usize = 64;
const MAX_MATHML_ELEMENTS: usize = 20_000;

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => {}
            c => out.push(c),
        }
    }
}

fn write_mathml(node: &XmlNode, out: &mut String, depth: usize, count: &mut usize) -> bool {
    *count += 1;
    if depth > MAX_MATHML_DEPTH || *count > MAX_MATHML_ELEMENTS {
        return false;
    }
    let name = node.name.rsplit(':').next().unwrap_or(&node.name);
    if !MATHML_ELEMENTS.contains(&name) {
        return false;
    }
    out.push('<');
    out.push_str(name);
    for (k, v) in &node.attrs {
        let key = k.rsplit(':').next().unwrap_or(k);
        // Only the attributes listed; no event handlers, links or style.
        if !MATHML_ATTRIBUTES.contains(&key) {
            continue;
        }
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        escape(v, out);
        out.push('"');
    }
    out.push('>');
    escape(&node.text, out);
    for child in &node.children {
        if !write_mathml(child, out, depth + 1, count) {
            return false;
        }
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
    true
}

/// The equation re-written from its parsed form, keeping only the MathML
/// elements and attributes listed above; `None` when it is not exactly one
/// `<math>` element made of those (the caller then writes the equation's plain
/// text instead).
pub fn safe_mathml(mathml: &str) -> Option<String> {
    let root = xmltree::parse(mathml.trim().as_bytes()).ok()?;
    if root.name.rsplit(':').next() != Some("math") {
        return None;
    }
    let mut out = String::with_capacity(mathml.len());
    let mut count = 0;
    write_mathml(&root, &mut out, 0, &mut count).then_some(out)
}


/// `rel` (already percent-decoded) as a file inside `base`, or `None` when it
/// would reach outside it: an absolute or network path, a drive or stream
/// (`C:`, `file::$DATA`), a `..` step, or a link that leads out of the folder.
/// The file must exist.
pub fn resolve_under(base: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    let rel = rel.trim();
    if rel.is_empty() || rel.chars().any(|c| c == '\0' || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return None;
    }
    let is_separator = |c: char| c == '/' || c == '\\';
    if rel.starts_with(is_separator) {
        return None;
    }
    if rel.split(is_separator).any(|part| part == "..") {
        return None;
    }
    let base = base.canonicalize().ok()?;
    let full = base.join(rel).canonicalize().ok()?;
    (full.starts_with(&base) && full.is_file()).then_some(full)
}

/// Whether `bytes` start like a picture the editor can show (PNG, JPEG, GIF,
/// WebP, BMP or SVG), so an unrelated file is never taken in as an image.
pub fn looks_like_image(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || bytes.starts_with(b"BM")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
            head.contains("<svg")
        }
}

/// The largest picture taken from a page being opened.
pub const MAX_IMPORTED_IMAGE_BYTES: usize = 64 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_allow_the_safe_forms_only() {
        for ok in ["https://example.com/a?b=c#d", "http://example.com", "mailto:a@b.com", "tel:+27123", "#section", "page2.html", "../up/page.html", "folder/file.html#x"] {
            assert_eq!(safe_href(ok).as_deref(), Some(ok), "{ok}");
        }
        for bad in [
            "javascript:alert(1)", "JaVaScRiPt:alert(1)", "java\tscript:alert(1)", " javascript:alert(1)", "java\nscript:alert(1)",
            "data:text/html;base64,PHNjcmlwdD4=", "vbscript:x", "file:///C:/Windows/win.ini", "\\\\server\\share\\x", "//evil.example/x",
            "ms-msdt:/id", "search-ms:query=x", "", "   ",
        ] {
            assert_eq!(safe_href(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn css_values_cannot_close_the_rule_or_the_style_element() {
        assert_eq!(css_font_name("Times New Roman"), "Times New Roman");
        let hostile = css_font_name("x'}</style><script>alert(1)</script>{a:'");
        assert!(!hostile.contains(['<', '>', '\'', '"', '{', '}', ';', '(', ')']), "{hostile}");
        for ok in ["#fff", "#ff0000", "#ff000080", "red", "rgb(1, 2, 3)", "rgba(1,2,3,0.5)"] {
            assert_eq!(css_colour(ok).as_deref(), Some(ok));
        }
        for bad in ["red;background:url(http://x/a)", "red}</style>", "url(x)", "expression(alert(1))", "#12", "javascript:x"] {
            assert_eq!(css_colour(bad), None, "{bad}");
        }
    }

    #[test]
    fn mathml_keeps_a_plain_equation() {
        let m = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"block\"><mfrac><mn>1</mn><mi>x</mi></mfrac></math>";
        let out = safe_mathml(m).unwrap();
        assert!(out.starts_with("<math") && out.contains("<mfrac><mn>1</mn><mi>x</mi></mfrac>") && out.contains("display=\"block\""), "{out}");
    }

    #[test]
    fn mathml_refuses_anything_that_is_not_one_math_element_of_known_parts() {
        for bad in [
            "<math></math><script>alert(1)</script>",
            "<math><mi>x</mi><script>alert(1)</script></math>",
            "<math><mi><img src=x onerror=alert(1)></mi></math>",
            "<math><annotation-xml encoding=\"text/html\"><iframe src=\"javascript:1\"/></annotation-xml></math>",
            "<script>alert(1)</script>",
            "<math><maction actiontype=\"statusline\"/></math>",
            "not xml at all <math>",
        ] {
            assert_eq!(safe_mathml(bad), None, "{bad}");
        }
    }

    #[test]
    fn mathml_drops_unlisted_attributes_and_escapes_text() {
        let out = safe_mathml("<math onclick=\"alert(1)\" href=\"javascript:1\" style=\"x\"><mtext>a &lt; b &amp; c</mtext></math>").unwrap();
        assert!(!out.contains("onclick") && !out.contains("href") && !out.contains("style"), "{out}");
        assert!(out.contains("a &lt; b &amp; c"), "{out}");
    }

    #[test]
    fn mathml_depth_is_limited() {
        let deep = format!("<math>{}<mi>x</mi>{}</math>", "<mrow>".repeat(200), "</mrow>".repeat(200));
        assert_eq!(safe_mathml(&deep), None);
    }

    #[test]
    fn resolve_under_stays_inside_the_folder() {
        let root = std::env::temp_dir().join(format!("scanmaster_resolve_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("site/images")).unwrap();
        std::fs::write(root.join("site/images/a.png"), b"x").unwrap();
        std::fs::write(root.join("secret.txt"), b"secret").unwrap();
        let base = root.join("site");
        assert!(resolve_under(&base, "images/a.png").is_some());
        assert!(resolve_under(&base, "./images/a.png").is_some());
        let bad_paths = [
            "../secret.txt",
            "images/../../secret.txt",
            "..\\secret.txt",
            "/secret.txt",
            "\\\\server\\share\\x.png",
            "C:\\Windows\\win.ini",
            "images/a.png:stream",
            "missing.png",
            "images",
            "",
            "images/a.png\0.txt",
        ];
        for bad in bad_paths {
            assert!(resolve_under(&base, bad).is_none(), "{bad:?}");
        }
        let absolute = root.join("secret.txt").to_string_lossy().to_string();
        assert!(resolve_under(&base, &absolute).is_none(), "an absolute path was accepted");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_pictures_are_taken_as_images() {
        assert!(looks_like_image(&[0x89, b'P', b'N', b'G', 1, 2]));
        assert!(looks_like_image(b"<?xml version=\"1.0\"?><svg xmlns=\"x\"/>"));
        assert!(!looks_like_image(b"[boot loader]\r\ntimeout=30"));
        assert!(!looks_like_image(b""));
        assert!(!looks_like_image(b"MZ\x90\x00"));
    }
}
