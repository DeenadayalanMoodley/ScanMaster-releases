//! Style sheets for the formats that take CSS (web pages, EPUB, DAISY 2.02 and DAISY 3): the class names
//! ScanMaster writes for formatting, the rule for each, and reading them back.
//!
//! A class says what it does (`align-center`, `size-12pt`, `font-Arial`) or names a style
//! (`style-Caption`, `char-Speaker_20_1`; other characters as `_hex_`, as OpenDocument does), so a class
//! can be turned back into its formatting without reading the style sheet.

use crate::html::{self, HtmlNode};
use crate::Style;
use std::collections::{BTreeSet, HashMap};

/// The `<meta>` name that says a page's classes are ScanMaster's own.
pub(crate) const CLASSES_META: &str = "scanmaster:classes";

/// (CSS property, the start of its class name).
const PROPERTIES: &[(&str, &str)] = &[
    ("text-align", "align-"),
    ("margin-left", "indent-left-"),
    ("margin-right", "indent-right-"),
    ("text-indent", "indent-first-"),
    ("margin-top", "space-before-"),
    ("margin-bottom", "space-after-"),
    ("line-height", "line-spacing-"),
    ("font-family", "font-"),
    ("font-size", "size-"),
    ("color", "color-"),
    ("background-color", "highlight-"),
];

/// `v` as part of a class name.
pub(crate) fn encode(v: &str) -> String {
    let mut out = String::new();
    for c in v.chars() {
        if c.is_alphanumeric() || c == '-' {
            out.push(c);
        } else {
            out.push_str(&format!("_{:x}_", u32::from(c)));
        }
    }
    out
}

pub(crate) fn decode(v: &str) -> Option<String> {
    let mut out = String::new();
    for (i, part) in v.split('_').enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
        } else {
            out.push(char::from_u32(u32::from_str_radix(part, 16).ok()?)?);
        }
    }
    Some(out)
}

fn is_hex_colour(v: &str) -> bool {
    matches!(v.len(), 3 | 4 | 6 | 8) && v.chars().all(|c| c.is_ascii_hexdigit())
}

/// The classes for CSS this program writes (`text-align:center;margin-left:18pt;`); nothing when a
/// declaration has no class.
pub(crate) fn classes_for(css: &str) -> Option<Vec<String>> {
    css.split(';')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| {
            let (property, value) = d.split_once(':')?;
            let prefix = PROPERTIES.iter().find(|p| p.0 == property.trim())?.1;
            let mut value = value.trim().trim_matches('\'');
            if matches!(prefix, "color-" | "highlight-") {
                value = value.strip_prefix('#').unwrap_or(value);
            }
            let class = format!("{prefix}{}", encode(value));
            declaration(&class).map(|_| class)
        })
        .collect()
}

/// The CSS declaration a formatting class stands for.
pub(crate) fn declaration(class: &str) -> Option<String> {
    let (property, value) = PROPERTIES.iter().find_map(|(property, prefix)| Some((*property, class.strip_prefix(prefix)?)))?;
    let value = decode(value)?;
    let value = match property {
        "text-align" => matches!(value.as_str(), "left" | "center" | "right" | "justify").then_some(value)?,
        "font-family" => {
            let name = crate::safe_markup::css_font_name(&value);
            if name.is_empty() {
                return None;
            }
            format!("'{name}'")
        }
        "color" | "background-color" => {
            if is_hex_colour(&value) {
                format!("#{value}")
            } else {
                crate::safe_markup::css_colour(&value)?
            }
        }
        _ => {
            let number = value.strip_suffix("pt").unwrap_or(&value);
            number.parse::<f64>().ok().filter(|n| n.is_finite())?;
            value
        }
    };
    Some(format!("{property}:{value};"))
}

/// The rule of a named style.
fn style_declarations(s: &Style) -> String {
    let mut css = String::new();
    if let Some(face) = s.font_face.as_deref().map(crate::safe_markup::css_font_name).filter(|f| !f.is_empty()) {
        css.push_str(&format!("font-family:'{face}';"));
    }
    if let Some(size) = s.font_size.filter(|v| *v > 0) {
        css.push_str(&format!("font-size:{}pt;", f64::from(size) / 2.0));
    }
    if let Some(bold) = s.bold {
        css.push_str(if bold { "font-weight:bold;" } else { "font-weight:normal;" });
    }
    if let Some(italic) = s.italic {
        css.push_str(if italic { "font-style:italic;" } else { "font-style:normal;" });
    }
    if s.underline == Some(true) {
        css.push_str("text-decoration:underline;");
    }
    if let Some(colour) = s.colour.as_deref().and_then(crate::safe_markup::css_colour) {
        css.push_str(&format!("color:{colour};"));
    }
    if let Some(a @ ("left" | "center" | "right" | "justify")) = s.alignment.as_deref() {
        css.push_str(&format!("text-align:{a};"));
    }
    for (property, twips) in [("margin-top", s.space_before), ("margin-bottom", s.space_after), ("margin-left", s.indent_left), ("margin-right", s.indent_right), ("text-indent", s.indent_first)] {
        if let Some(t) = twips.filter(|t| *t != 0) {
            css.push_str(&format!("{property}:{}pt;", f64::from(t) / 20.0));
        }
    }
    if let Some(line) = s.line_spacing.filter(|v| *v > 0) {
        css.push_str(&format!("line-height:{};", f64::from(line) / 240.0));
    }
    css
}

/// The rules for the classes used. Named styles come first, so that formatting applied on top of a style
/// wins. Nothing is marked `!important`: a reader's own style sheet must be able to override these.
pub(crate) fn rules(used: &BTreeSet<String>, styles: &HashMap<String, Style>) -> String {
    let defaults = crate::builtin_styles::create_default();
    let mut out = String::new();
    for prefix in ["style-", "char-"] {
        for class in used {
            let Some(name) = class.strip_prefix(prefix).and_then(decode) else { continue };
            if let Some(css) = styles.get(&name).or_else(|| defaults.get(&name)).map(style_declarations).filter(|c| !c.is_empty()) {
                out.push_str(&format!(".{class} {{ {css} }}\n"));
            }
        }
    }
    for class in used {
        if let Some(css) = declaration(class) {
            out.push_str(&format!(".{class} {{ {css} }}\n"));
        }
    }
    if used.contains("table-center") {
        out.push_str(".table-center { margin-left:auto; margin-right:auto; }\n");
    }
    if used.contains("table-right") {
        out.push_str(".table-right { margin-left:auto; }\n");
    }
    if used.contains("underline") {
        out.push_str(".underline { text-decoration:underline; }\n");
    }
    if used.contains("strike") {
        out.push_str(".strike { text-decoration:line-through; }\n");
    }
    if used.contains("underline") && used.contains("strike") {
        out.push_str(".underline.strike { text-decoration:underline line-through; }\n");
    }
    out
}

/// Every class named in a document's `class` attributes.
pub(crate) fn classes_in(markup: &str) -> BTreeSet<String> {
    let class = regex::Regex::new(r#"\sclass="([^"]*)""#).expect("valid regex");
    class.captures_iter(markup).flat_map(|c| c[1].split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect()
}

fn unescape(v: &str) -> String {
    v.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// Turns the `style="..."` ScanMaster writes on paragraphs and text into classes, and gives a named style
/// its class (the `data-style` and `data-char-style` attributes stay: they carry the name). Tables keep
/// their own attributes. Adds the classes to `used`.
pub(crate) fn classify(markup: &str, used: &mut BTreeSet<String>) -> String {
    let tag = regex::Regex::new(r#"<(p|h[1-6]|li|blockquote|pre|span)((?:\s+[^\s=/>]+(?:="[^"]*")?)*)(\s*/?)>"#).expect("valid regex");
    let attribute = regex::Regex::new(r#"\s+([^\s=/>]+)(?:="([^"]*)")?"#).expect("valid regex");
    tag.replace_all(markup, |t: &regex::Captures| {
        let mut classes: Vec<String> = Vec::new();
        let mut kept = String::new();
        for a in attribute.captures_iter(&t[2]) {
            let value = a.get(2).map_or("", |m| m.as_str());
            match &a[1] {
                "class" => {
                    classes.extend(value.split_whitespace().map(str::to_string));
                    continue;
                }
                "style" => {
                    if let Some(found) = classes_for(&unescape(value)) {
                        classes.extend(found);
                        continue;
                    }
                }
                "data-style" => classes.push(format!("style-{}", encode(&unescape(value)))),
                "data-char-style" => classes.push(format!("char-{}", encode(&unescape(value)))),
                _ => {}
            }
            kept.push_str(&a[0]);
        }
        if classes.is_empty() {
            return t[0].to_string();
        }
        used.extend(classes.iter().cloned());
        format!("<{} class=\"{}\"{kept}{}>", &t[1], html::esc_attr(&classes.join(" ")), &t[3])
    })
    .into_owned()
}

/// Gives each element of a read page the `style` its formatting classes stand for.
pub(crate) fn apply_classes(node: &mut HtmlNode) {
    let HtmlNode::Element { attrs, children, .. } = node else { return };
    let css: String = attrs
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("class"))
        .flat_map(|(_, v)| v.split_whitespace())
        .filter_map(declaration)
        .collect();
    if !css.is_empty() {
        match attrs.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("style")) {
            Some((_, style)) => *style = format!("{css}{style}"),
            None => attrs.push(("style".to_string(), css)),
        }
    }
    for child in children {
        apply_classes(child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_becomes_classes_and_comes_back() {
        let css = "text-align:center;margin-left:18pt;text-indent:-7.2pt;line-height:1.5;font-family:'Times New Roman';font-size:11.5pt;color:#FF0000;background-color:yellow;";
        let classes = classes_for(css).unwrap();
        assert_eq!(classes[0], "align-center");
        assert!(classes.contains(&"font-Times_20_New_20_Roman".to_string()) && classes.contains(&"color-FF0000".to_string()), "{classes:?}");
        assert_eq!(classes.iter().filter_map(|c| declaration(c)).collect::<String>(), css);
        assert_eq!(decode(&encode("A_b %\u{e9}.")).as_deref(), Some("A_b %\u{e9}."));
    }

    #[test]
    fn a_hostile_class_makes_no_css() {
        assert_eq!(declaration(&format!("font-{}", encode("x';} body{display:none"))).as_deref(), Some("font-family:'x bodydisplaynone';"));
        assert_eq!(declaration(&format!("color-{}", encode("red;}"))), None);
        assert_eq!(declaration(&format!("size-{}", encode("1pt;x:y"))), None);
        assert_eq!(declaration("align-evil"), None);
    }

    #[test]
    fn markup_is_classified_without_touching_tables_or_text() {
        let mut used = BTreeSet::new();
        let out = classify("<p style=\"text-align:right;\" data-style=\"Caption\">a style=\"x\" <span class=\"comment\" title=\"a > b\" style=\"color:#00FF00;\">b</span></p><td style=\"background-color:#112233\">c</td>", &mut used);
        assert_eq!(out, "<p class=\"align-right style-Caption\" data-style=\"Caption\">a style=\"x\" <span class=\"comment color-00FF00\" title=\"a > b\">b</span></p><td style=\"background-color:#112233\">c</td>");
        let css = rules(&used, &HashMap::new());
        assert!(css.contains(".align-right { text-align:right; }") && css.contains(".color-00FF00 { color:#00FF00; }") && css.contains(".style-Caption {"), "{css}");
    }
}
