//! Prints a PDF's structure (tag) tree: each element's type, language, alt
//! text, heading title, table header scope and how much marked content it
//! holds - to check a tagged PDF export by eye.
//!
//! cargo run -p scanmaster-core --release --example pdf_struct_dump -- file.pdf

use lopdf::{Dictionary, Document, Object};

fn text(doc: &Document, o: &Object) -> Option<String> {
    let o = match o {
        Object::Reference(r) => doc.get_object(*r).ok()?,
        o => o,
    };
    let bytes = o.as_str().ok()?;
    Some(if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..].chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    })
}

fn dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match o {
        Object::Reference(r) => doc.get_dictionary(*r).ok(),
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

fn walk(doc: &Document, node: &Dictionary, depth: usize, marked: &mut usize) {
    let kind = node.get(b"S").and_then(|s| s.as_name()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
    let mut line = format!("{}{kind}", "  ".repeat(depth));
    for (key, label) in [(&b"Lang"[..], "lang"), (b"Alt", "alt"), (b"T", "title"), (b"ActualText", "actual")] {
        if let Some(v) = node.get(key).ok().and_then(|o| text(doc, o)) {
            line.push_str(&format!(" {label}={v:?}"));
        }
    }
    // Attributes: one dictionary or an array of them.
    let attr_dicts: Vec<&Dictionary> = match node.get(b"A") {
        Ok(Object::Array(items)) => items.iter().filter_map(|o| dict(doc, o)).collect(),
        Ok(o) => dict(doc, o).into_iter().collect(),
        Err(_) => Vec::new(),
    };
    for a in attr_dicts {
        for key in [&b"Scope"[..], b"ListNumbering"] {
            if let Ok(v) = a.get(key).and_then(|v| v.as_name()) {
                line.push_str(&format!(" {}={}", String::from_utf8_lossy(key), String::from_utf8_lossy(v)));
            }
        }
    }
    let mut kids_out = Vec::new();
    let mut mcids = 0;
    if let Ok(k) = node.get(b"K") {
        let items: Vec<&Object> = match k {
            Object::Array(a) => a.iter().collect(),
            o => vec![o],
        };
        for item in items {
            match item {
                Object::Integer(_) => mcids += 1,
                o => match dict(doc, o) {
                    Some(d) if d.get(b"S").is_ok() => kids_out.push(d),
                    Some(_) => mcids += 1, // marked-content reference
                    None => {}
                },
            }
        }
    }
    if mcids > 0 {
        line.push_str(&format!(" [{mcids} content]"));
        *marked += mcids;
    }
    println!("{line}");
    for kid in kids_out {
        walk(doc, kid, depth + 1, marked);
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: pdf_struct_dump file.pdf");
    let doc = Document::load(&path).expect("load PDF");
    let catalog = doc.catalog().expect("catalog");
    let lang = catalog.get(b"Lang").ok().and_then(|o| text(&doc, o));
    let marked = catalog.get(b"MarkInfo").ok().and_then(|o| dict(&doc, o)).and_then(|d| d.get(b"Marked").ok()).and_then(|m| m.as_bool().ok());
    let title_shown = catalog.get(b"ViewerPreferences").ok().and_then(|o| dict(&doc, o)).and_then(|d| d.get(b"DisplayDocTitle").ok()).and_then(|m| m.as_bool().ok());
    let outlines = catalog.get(b"Outlines").is_ok();
    println!("pages: {}, document language: {lang:?}, marked: {marked:?}, shows title: {title_shown:?}, bookmarks: {outlines}", doc.get_pages().len());
    let raw = std::fs::read(&path).unwrap();
    println!("PDF/UA identifier in metadata: {}", String::from_utf8_lossy(&raw).contains("pdfuaid:part"));
    let root = catalog.get(b"StructTreeRoot").ok().and_then(|o| dict(&doc, o)).expect("no StructTreeRoot: the PDF is not tagged");
    let mut marked_total = 0;
    if let Ok(k) = root.get(b"K") {
        let items: Vec<&Object> = match k {
            Object::Array(a) => a.iter().collect(),
            o => vec![o],
        };
        for item in items {
            if let Some(d) = dict(&doc, item) {
                walk(&doc, d, 0, &mut marked_total);
            }
        }
    }
    println!("marked content pieces in the tree: {marked_total}");
}
