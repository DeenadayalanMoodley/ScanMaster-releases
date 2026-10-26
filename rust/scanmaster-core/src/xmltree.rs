//! Minimal generic XML element tree, used as an intermediate representation
//! for `smdx.rs` - the Rust equivalent of building/walking `System.Xml.Linq`'s
//! `XElement` in `SmdxWriter.cs`/`SmdxReader.cs`. `quick-xml`'s own event API
//! (`Reader`/`Writer`) is lower-level than `XElement`, so parsing once into
//! this small tree lets `smdx.rs`'s `parse_document`/`build_document`
//! closely mirror the C# code's own `ParseX`/`BuildX` shape (attribute
//! lookups, named-child lookups) instead of hand-rolling a state machine per
//! element type.
//!
//! Deliberate, flagged simplification vs. the C# reader: this is NOT
//! namespace-aware. `SmdxReader.cs` filters child elements by
//! `e.Name.Namespace != _ns`; this tree matches purely by local tag name
//! (there is exactly one element namespace in the .smdx format today, and
//! the declared `xmlns:ssml` prefix is - confirmed by reading
//! `SmdxWriter.cs` - never actually applied to any element or attribute
//! name, only declared, so this is a real, working simplification for the
//! current format, not a guess).

use std::io::Cursor;

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

#[derive(Debug, Clone, Default)]
pub struct XmlNode {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XmlNode>,
    /// Concatenated text content of direct text children, matching
    /// `XElement.Value` for elements whose only non-element content is
    /// plain text (true for every leaf-text case this format uses, i.e.
    /// `<run>text</run>`).
    pub text: String,
}

impl XmlNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The element as XML text, with `xmlns` as its default namespace when one is given (the tree
    /// keeps local names only, so a namespace the element came with has to be said again).
    pub fn to_xml_string(&self, xmlns: Option<&str>) -> String {
        fn escape(s: &str, out: &mut String) {
            for c in s.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    _ => out.push(c),
                }
            }
        }
        fn write(n: &XmlNode, xmlns: Option<&str>, out: &mut String) {
            out.push('<');
            out.push_str(&n.name);
            if let Some(ns) = xmlns {
                out.push_str(" xmlns=\"");
                escape(ns, out);
                out.push('"');
            }
            for (k, v) in &n.attrs {
                out.push(' ');
                out.push_str(k);
                out.push_str("=\"");
                escape(v, out);
                out.push('"');
            }
            if n.children.is_empty() && n.text.is_empty() {
                out.push_str("/>");
                return;
            }
            out.push('>');
            escape(&n.text, out);
            for c in &n.children {
                write(c, None, out);
            }
            out.push_str("</");
            out.push_str(&n.name);
            out.push('>');
        }
        let mut out = String::new();
        write(self, xmlns, &mut out);
        out
    }

    pub fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
        self.children.iter().filter(move |c| c.name == name)
    }
}

/// Parses XML bytes into a single root `XmlNode` tree. Returns an error for
/// malformed XML or a document with no root element.
pub fn parse(xml: &[u8]) -> Result<XmlNode, quick_xml::Error> {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    // Deliberately NOT calling `trim_text(true)`: it trims leading/trailing
    // whitespace on every text event, not just whitespace-only ones, which
    // would silently corrupt a `<run>` whose text has meaningful leading/
    // trailing spaces (e.g. "Plain, " immediately before an adjacent run) -
    // `document_to_xml_bytes` never emits indentation whitespace between
    // elements (no pretty-printing), so there is nothing to trim anyway.

    let mut root: Option<XmlNode> = None;
    // Stack of (node-being-built, its-parent-index-in-`stack`) is unnecessary
    // here - a plain stack of open nodes is enough since we pop-and-attach on
    // every End event.
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => {
                if stack.len() >= crate::limits::MAX_XML_DEPTH {
                    return Err(crate::limits::depth_error());
                }
                stack.push(node_from_start(&e)?)
            }
            Event::Empty(e) => {
                let node = node_from_start(&e)?;
                attach(&mut stack, &mut root, node);
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    let decoded = t.decode()?;
                    top.text.push_str(&quick_xml::escape::unescape(&decoded)?);
                }
            }
            // `&amp;`, `&lt;`, `&#233;` and so on come as events of their
            // own, between the text around them; without this they were
            // dropped ("Fish & Chips" read back as "Fish  Chips").
            Event::GeneralRef(r) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match r.decode().ok().as_deref() {
                        Some("amp") => Some('&'),
                        Some("lt") => Some('<'),
                        Some("gt") => Some('>'),
                        Some("quot") => Some('"'),
                        Some("apos") => Some('\''),
                        _ => None,
                    },
                };
                if let (Some(c), Some(top)) = (resolved, stack.last_mut()) {
                    top.text.push(c);
                }
            }
            Event::End(_) => {
                let node = stack.pop().expect("End event with no matching Start");
                attach(&mut stack, &mut root, node);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    root.ok_or_else(|| {
        quick_xml::Error::Io(std::sync::Arc::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "no root element found",
        )))
    })
}

fn attach(stack: &mut [XmlNode], root: &mut Option<XmlNode>, node: XmlNode) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else {
        *root = Some(node);
    }
}

fn node_from_start(e: &BytesStart) -> Result<XmlNode, quick_xml::Error> {
    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    // Local-name-only, per this module's documented namespace simplification:
    // `document`, not `d:document` (there is no prefix in this format's
    // elements, but strip one defensively if a producer ever adds one).
    let local_name = name.rsplit(':').next().unwrap_or(&name).to_string();

    let mut attrs = Vec::new();
    for attr in e.attributes() {
        let attr = attr?;
        let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
        if key == "xmlns" || key.starts_with("xmlns:") {
            continue;
        }
        // `unescape_value` is deprecated in favor of `normalized_value`
        // (which needs an XML-version parameter this format doesn't track);
        // the deprecated API is still correct for the well-formed XML 1.0
        // documents this format writes, so kept deliberately.
        #[allow(deprecated)]
        let value = attr.unescape_value()?.into_owned();
        attrs.push((key, value));
    }

    Ok(XmlNode {
        name: local_name,
        attrs,
        children: Vec::new(),
        text: String::new(),
    })
}

#[cfg(test)]
mod tests {
    /// Real bug this guards against: nesting was unlimited, so a file of a few
    /// hundred thousand `<a>` tags could overflow the stack when the tree was
    /// walked or dropped.
    #[test]
    fn very_deep_nesting_is_refused_not_followed() {
        let deep = format!("{}{}", "<a>".repeat(100_000), "</a>".repeat(100_000));
        assert!(parse(deep.as_bytes()).is_err());
        let fine = format!("{}x{}", "<a>".repeat(100), "</a>".repeat(100));
        assert!(parse(fine.as_bytes()).is_ok());
    }

    use super::*;

    #[test]
    fn parses_well_formed_nested_xml() {
        let xml = br#"<root a="1"><child>text</child><child2/></root>"#;
        let root = parse(xml).expect("well-formed xml");
        assert_eq!(root.name, "root");
        assert_eq!(root.attr("a"), Some("1"));
        assert_eq!(root.children.len(), 2);
        assert_eq!(root.child("child").unwrap().text, "text");
    }

    /// Stability regression: `Event::End(_) => stack.pop().expect(...)` in
    /// `parse` relies on quick-xml's own `check_end_names` validation (on by
    /// default) to reject a mismatched/orphan closing tag via `?` BEFORE
    /// that arm ever runs. This is used on real, untrusted `.docx`/`.epub`
    /// XML (`docx.rs`, `epub.rs`) - confirmed here rather than just assumed,
    /// so malformed XML from a corrupted or hand-edited file returns a
    /// normal `Err` and never panics the whole app.
    #[test]
    fn malformed_xml_returns_err_not_panic() {
        let cases: &[&[u8]] = &[
            b"<root><a>text</b></root>",     // mismatched closing tag name
            b"<root></root></root>",         // extra closing tag past the root
            b"<root><a>unterminated",        // truncated, never closed
            b"",                             // empty input
            b"not xml at all",
        ];
        for xml in cases {
            let result = parse(xml);
            assert!(result.is_err(), "expected Err for {:?}, got {:?}", String::from_utf8_lossy(xml), result.map(|n| n.name));
        }
    }
}
