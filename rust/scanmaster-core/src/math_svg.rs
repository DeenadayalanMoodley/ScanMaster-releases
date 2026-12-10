//! A picture (SVG) of a MathML equation, for the fallback image NIMAS asks of every equation
//! (`altimg`). The glyphs are drawn as outlines from a mathematics font, so the picture needs no font to
//! be shown. It lays out presentation MathML: rows, identifiers, numbers, operators, fractions, scripts,
//! roots, over- and under-marks, fences and tables.

use crate::html::{self, HtmlNode};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// A laid-out piece: its size about the baseline (font units, y downwards) and its drawing.
#[derive(Default)]
struct Piece {
    width: f32,
    ascent: f32,
    descent: f32,
    svg: String,
}

impl Piece {
    /// Adds `other` with its baseline at (`x`, `y`) from this piece's.
    fn place(&mut self, other: &Piece, x: f32, y: f32) {
        if !other.svg.is_empty() {
            self.svg.push_str(&format!("<g transform=\"translate({x:.1} {y:.1})\">{}</g>", other.svg));
        }
        self.width = self.width.max(x + other.width);
        self.ascent = self.ascent.max(other.ascent - y);
        self.descent = self.descent.max(other.descent + y);
    }

    fn rule(&mut self, x: f32, y: f32, width: f32, height: f32) {
        self.svg.push_str(&format!("<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{width:.1}\" height=\"{height:.1}\"/>"));
        self.width = self.width.max(x + width);
        self.ascent = self.ascent.max(-y);
        self.descent = self.descent.max(y + height);
    }
}

struct Path(String);

impl OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push_str(&format!("M{x} {y}"));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push_str(&format!("L{x} {y}"));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push_str(&format!("Q{x1} {y1} {x} {y}"));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.push_str(&format!("C{x1} {y1} {x2} {y2} {x} {y}"));
    }
    fn close(&mut self) {
        self.0.push('Z');
    }
}

const FENCES: &str = "()[]{}|\u{2016}\u{2308}\u{2309}\u{230A}\u{230B}\u{27E8}\u{27E9}";
const BIG: &str = "\u{2211}\u{220F}\u{2210}\u{222B}\u{222C}\u{222D}\u{222E}\u{22C0}\u{22C1}\u{22C2}\u{22C3}";
/// Operators with a space each side (relations and binary operators).
const SPACED: &str = "+-=<>\u{2212}\u{00B1}\u{2213}\u{00D7}\u{00F7}\u{22C5}\u{2260}\u{2248}\u{2261}\u{2264}\u{2265}\u{2192}\u{2190}\u{2194}\u{21D2}\u{21D4}\u{2208}\u{2209}\u{2282}\u{2286}\u{222A}\u{2229}\u{223C}\u{2245}\u{221D}";

fn text_of(n: &HtmlNode) -> String {
    match n {
        HtmlNode::Text(t) => t.clone(),
        HtmlNode::Element { children, .. } => children.iter().map(text_of).collect(),
    }
}

fn name_of(n: &HtmlNode) -> &str {
    match n {
        HtmlNode::Element { name, .. } => name.rsplit(':').next().unwrap_or(name),
        HtmlNode::Text(_) => "",
    }
}

fn elements(n: &HtmlNode) -> Vec<&HtmlNode> {
    match n {
        HtmlNode::Element { children, .. } => children.iter().filter(|c| matches!(c, HtmlNode::Element { .. })).collect(),
        HtmlNode::Text(_) => Vec::new(),
    }
}

/// The italic letter of mathematics for a variable.
fn italic(c: char) -> char {
    let code = match c {
        'h' => 0x210E,
        'a'..='z' => 0x1D44E + (u32::from(c) - u32::from('a')),
        'A'..='Z' => 0x1D434 + (u32::from(c) - u32::from('A')),
        '\u{3B1}'..='\u{3C9}' => 0x1D6FC + (u32::from(c) - 0x3B1),
        _ => u32::from(c),
    };
    char::from_u32(code).unwrap_or(c)
}

struct Layout<'a> {
    face: Face<'a>,
    em: f32,
}

impl Layout<'_> {
    fn glyph(&self, c: char) -> GlyphId {
        self.face.glyph_index(c).unwrap_or(GlyphId(0))
    }

    /// One glyph, scaled across by `sx` and up by `sy`, its baseline moved down by `dy`.
    fn shaped(&self, c: char, sx: f32, sy: f32, dy: f32) -> Piece {
        let id = self.glyph(c);
        let mut path = Path(String::new());
        let bounds = self.face.outline_glyph(id, &mut path);
        let advance = f32::from(self.face.glyph_hor_advance(id).unwrap_or(0)) * sx;
        let (top, bottom) = bounds.map_or((0.0, 0.0), |b| (f32::from(b.y_max) * sy, f32::from(b.y_min) * sy));
        let svg = if path.0.is_empty() { String::new() } else { format!("<path transform=\"translate(0 {dy:.1}) scale({sx:.3} {:.3})\" d=\"{}\"/>", -sy, path.0) };
        Piece { width: advance, ascent: (top - dy).max(0.0), descent: (dy - bottom).max(0.0), svg }
    }

    fn word(&self, text: &str, size: f32) -> Piece {
        let mut out = Piece::default();
        for c in text.chars() {
            let c = if self.face.glyph_index(c).is_some() { c } else { '?' };
            let piece = self.shaped(c, size, size, 0.0);
            let x = out.width;
            out.place(&piece, x, 0.0);
            out.width = x + piece.width;
        }
        out
    }

    /// A bracket or bar as tall as what it goes round.
    fn fence(&self, c: char, ascent: f32, descent: f32, size: f32) -> Piece {
        let plain = self.shaped(c, size, size, 0.0);
        let height = plain.ascent + plain.descent;
        let wanted = ascent + descent;
        if height <= 0.0 || wanted <= height * 1.05 {
            return plain;
        }
        let stretch = size * wanted / height;
        // Stretched about the middle of what it encloses.
        let dy = descent - plain.descent * stretch / size;
        self.shaped(c, size, stretch, dy)
    }

    fn row(&self, nodes: &[&HtmlNode], size: f32) -> Piece {
        // Everything but the fences first: the fences are made to fit it.
        let fence_of = |n: &HtmlNode| -> Option<char> {
            let t = text_of(n);
            let mut chars = t.trim().chars();
            let c = chars.next()?;
            (name_of(n) == "mo" && chars.next().is_none() && FENCES.contains(c)).then_some(c)
        };
        let pieces: Vec<Option<Piece>> = nodes.iter().map(|n| if fence_of(n).is_some() { None } else { Some(self.node(n, size)) }).collect();
        let ascent = pieces.iter().flatten().fold(0.0f32, |a, p| a.max(p.ascent));
        let descent = pieces.iter().flatten().fold(0.0f32, |a, p| a.max(p.descent));
        let mut out = Piece::default();
        let mut previous_operator = true;
        for (n, piece) in nodes.iter().zip(pieces) {
            let operator = name_of(n) == "mo";
            let text = text_of(n);
            let text = text.trim();
            let spaced = operator && text.chars().count() == 1 && SPACED.contains(text) && !previous_operator;
            let before = if spaced { self.em * 0.22 * size } else { 0.0 };
            let after = if spaced { before } else if operator && matches!(text, "," | ";") { self.em * 0.17 * size } else { 0.0 };
            let piece = piece.unwrap_or_else(|| self.fence(fence_of(n).unwrap_or('|'), ascent, descent, size));
            let x = out.width + before;
            out.place(&piece, x, 0.0);
            out.width = x + piece.width + after;
            previous_operator = operator && !text.chars().all(|c| ")]}!".contains(c));
        }
        out
    }

    /// Marks above and below a base, centred.
    fn stacked(&self, base: Piece, over: Option<Piece>, under: Option<Piece>, size: f32) -> Piece {
        let gap = self.em * 0.08 * size;
        let width = [&base].iter().map(|p| p.width).chain(over.iter().map(|p| p.width)).chain(under.iter().map(|p| p.width)).fold(0.0f32, f32::max);
        let mut out = Piece { width, ..Default::default() };
        out.place(&base, (width - base.width) / 2.0, 0.0);
        if let Some(o) = over {
            out.place(&o, (width - o.width) / 2.0, -base.ascent - gap - o.descent);
        }
        if let Some(u) = under {
            out.place(&u, (width - u.width) / 2.0, base.descent + gap + u.ascent);
        }
        out
    }

    fn scripts(&self, base: Piece, sub: Option<Piece>, sup: Option<Piece>) -> Piece {
        let mut out = Piece::default();
        out.place(&base, 0.0, 0.0);
        let x = base.width;
        let up = (base.ascent - self.em * 0.30).max(self.em * 0.36);
        let down = (base.descent + self.em * 0.05).max(self.em * 0.18);
        if let Some(s) = sup {
            out.place(&s, x, -up);
        }
        if let Some(s) = sub {
            out.place(&s, x, down);
        }
        out
    }

    fn radical(&self, inside: Piece, index: Option<Piece>, size: f32) -> Piece {
        let line = self.em * 0.05 * size;
        let gap = self.em * 0.08 * size;
        let ascent = inside.ascent + gap + line;
        let sign = self.fence_like('\u{221A}', ascent, inside.descent, size);
        let mut out = Piece::default();
        let mut x = 0.0;
        if let Some(i) = index {
            x = (i.width - sign.width * 0.4).max(0.0);
            out.place(&i, 0.0, -ascent * 0.55);
        }
        out.place(&sign, x, 0.0);
        let start = x + sign.width;
        out.rule(start - line, -ascent, inside.width + line * 2.0, line);
        out.place(&inside, start, 0.0);
        out
    }

    fn fence_like(&self, c: char, ascent: f32, descent: f32, size: f32) -> Piece {
        let plain = self.shaped(c, size, size, 0.0);
        let height = plain.ascent + plain.descent;
        if height <= 0.0 {
            return plain;
        }
        let stretch = size * (ascent + descent) / height;
        let dy = descent - plain.descent * stretch / size;
        self.shaped(c, size, stretch, dy)
    }

    fn table(&self, node: &HtmlNode, size: f32) -> Piece {
        let rows: Vec<Vec<Piece>> = elements(node).iter().map(|r| elements(r).iter().map(|c| self.row(&elements(c), size)).collect()).collect();
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let widths: Vec<f32> = (0..columns).map(|c| rows.iter().filter_map(|r| r.get(c)).fold(0.0f32, |a, p| a.max(p.width))).collect();
        let gap = self.em * 0.6 * size;
        let line_gap = self.em * 0.3 * size;
        let heights: Vec<(f32, f32)> = rows.iter().map(|r| r.iter().fold((self.em * 0.6 * size, self.em * 0.2 * size), |(a, d), p| (a.max(p.ascent), d.max(p.descent)))).collect();
        let total: f32 = heights.iter().map(|(a, d)| a + d).sum::<f32>() + line_gap * rows.len().saturating_sub(1) as f32;
        let mut y = -total / 2.0 - self.em * 0.25 * size;
        let mut out = Piece::default();
        for (row, (ascent, descent)) in rows.iter().zip(heights) {
            y += ascent;
            let mut x = 0.0;
            for (c, cell) in row.iter().enumerate() {
                out.place(cell, x + (widths[c] - cell.width) / 2.0, y);
                x += widths[c] + gap;
            }
            y += descent + line_gap;
        }
        out.width = widths.iter().sum::<f32>() + gap * columns.saturating_sub(1) as f32;
        out
    }

    fn node(&self, n: &HtmlNode, size: f32) -> Piece {
        let HtmlNode::Element { children: _, .. } = n else { return Piece::default() };
        let kids = elements(n);
        let kid = |i: usize, scale: f32| kids.get(i).map(|k| self.node(k, size * scale)).unwrap_or_default();
        let text = || text_of(n).split_whitespace().collect::<Vec<_>>().join(" ");
        match name_of(n) {
            "mi" => {
                let t = text();
                let upright = html::attr_of(n, "mathvariant") == Some("normal") || t.chars().count() != 1;
                let t = if upright { t } else { t.chars().map(|c| if self.face.glyph_index(italic(c)).is_some() { italic(c) } else { c }).collect() };
                self.word(&t, size)
            }
            "mn" | "mtext" | "ms" => self.word(&text(), size),
            "mo" => {
                let t = text().replace('-', "\u{2212}");
                if t.chars().count() == 1 && BIG.contains(t.as_str()) {
                    let big = size * 1.45;
                    let p = self.shaped(t.chars().next().unwrap_or(' '), big, big, 0.0);
                    return p;
                }
                self.word(&t, size)
            }
            "mspace" => {
                let width = html::attr_of(n, "width").and_then(|w| w.trim_end_matches("em").parse::<f32>().ok()).unwrap_or(0.2);
                Piece { width: width * self.em * size, ..Default::default() }
            }
            "mfrac" => {
                let (top, bottom) = (kid(0, 0.9), kid(1, 0.9));
                let thick = if html::attr_of(n, "linethickness").is_some_and(|v| v.starts_with('0')) { 0.0 } else { self.em * 0.055 * size };
                let axis = self.em * 0.27 * size;
                let gap = self.em * 0.12 * size;
                let pad = self.em * 0.1 * size;
                let width = top.width.max(bottom.width) + pad * 2.0;
                let mut out = Piece { width, ..Default::default() };
                out.place(&top, (width - top.width) / 2.0, -axis - gap - top.descent);
                out.place(&bottom, (width - bottom.width) / 2.0, -axis + gap + bottom.ascent);
                if thick > 0.0 {
                    out.rule(0.0, -axis - thick / 2.0, width, thick);
                }
                out
            }
            "msup" => self.scripts(kid(0, 1.0), None, Some(kid(1, 0.7))),
            "msub" => self.scripts(kid(0, 1.0), Some(kid(1, 0.7)), None),
            "msubsup" => self.scripts(kid(0, 1.0), Some(kid(1, 0.7)), Some(kid(2, 0.7))),
            "mover" => self.stacked(kid(0, 1.0), Some(kid(1, 0.7)), None, size),
            "munder" => self.stacked(kid(0, 1.0), None, Some(kid(1, 0.7)), size),
            "munderover" => self.stacked(kid(0, 1.0), Some(kid(2, 0.7)), Some(kid(1, 0.7)), size),
            "msqrt" => self.radical(self.row(&kids, size), None, size),
            "mroot" => self.radical(kid(0, 1.0), Some(kid(1, 0.6)), size),
            "mtable" => self.table(n, size),
            "mfenced" => {
                let open = html::attr_of(n, "open").unwrap_or("(");
                let close = html::attr_of(n, "close").unwrap_or(")");
                let separator = html::attr_of(n, "separators").unwrap_or(",").trim().chars().next();
                let mut inside = Piece::default();
                for (i, k) in kids.iter().enumerate() {
                    if let Some(s) = separator.filter(|_| i > 0) {
                        let p = self.word(&s.to_string(), size);
                        let x = inside.width;
                        inside.place(&p, x, 0.0);
                        inside.width += self.em * 0.17 * size;
                    }
                    let p = self.node(k, size);
                    let x = inside.width;
                    inside.place(&p, x, 0.0);
                }
                let mut out = Piece::default();
                for (i, c) in [open.chars().next(), None, close.chars().next()].into_iter().enumerate() {
                    let p = match c {
                        Some(c) => self.fence(c, inside.ascent, inside.descent, size),
                        None if i == 1 => Piece { width: inside.width, ascent: inside.ascent, descent: inside.descent, svg: inside.svg.clone() },
                        None => continue,
                    };
                    let x = out.width;
                    out.place(&p, x, 0.0);
                    out.width = x + p.width;
                }
                out
            }
            "menclose" => {
                let inside = self.row(&kids, size);
                let line = self.em * 0.045 * size;
                let pad = self.em * 0.12 * size;
                let (width, top, height) = (inside.width + pad * 2.0, -inside.ascent - pad, inside.ascent + inside.descent + pad * 2.0);
                let mut out = Piece::default();
                out.place(&inside, pad, 0.0);
                for (x, y, w, h) in [(0.0, top, width, line), (0.0, top + height - line, width, line), (0.0, top, line, height), (width - line, top, line, height)] {
                    out.rule(x, y, w, h);
                }
                out
            }
            "mphantom" => {
                let mut p = self.row(&kids, size);
                p.svg.clear();
                p
            }
            "semantics" => kid(0, 1.0),
            "annotation" | "annotation-xml" => Piece::default(),
            _ => self.row(&kids, size),
        }
    }
}

/// The mathematics font of Windows (Cambria Math, the second face of cambria.ttc).
fn font() -> Option<Vec<u8>> {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    std::fs::read(std::path::Path::new(&windows).join("Fonts").join("cambria.ttc")).ok()
}

/// `mathml` as an SVG picture at 12 points, or why it cannot be drawn.
pub(crate) fn svg(mathml: &str) -> Result<String, String> {
    let root = html::parse_ordered(mathml.as_bytes()).map_err(|e| format!("the equation is not well-formed: {e}"))?;
    let data = font().ok_or("the mathematics font (Cambria Math) was not found")?;
    let face = Face::parse(&data, 1).or_else(|_| Face::parse(&data, 0)).map_err(|e| format!("the mathematics font cannot be read: {e}"))?;
    let em = f32::from(face.units_per_em());
    let piece = Layout { face, em }.node(&root, 1.0);
    if piece.svg.is_empty() {
        return Err("the equation has nothing to draw".into());
    }
    let pad = em * 0.1;
    let (width, height) = (piece.width + pad * 2.0, piece.ascent + piece.descent + pad * 2.0);
    let points = |units: f32| units * 12.0 / em;
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.2}pt\" height=\"{:.2}pt\" viewBox=\"0 0 {width:.1} {height:.1}\">\n<g fill=\"#000\" transform=\"translate({pad:.1} {:.1})\">{}</g>\n</svg>\n",
        points(width),
        points(height),
        piece.ascent + pad,
        piece.svg
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equations_are_drawn_as_outlines() {
        let m = "<math><mi>x</mi><mo>=</mo><mfrac><mrow><mo>-</mo><mi>b</mi><mo>\u{00B1}</mo><msqrt><msup><mi>b</mi><mn>2</mn></msup></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></math>";
        let picture = svg(m).unwrap();
        assert!(picture.contains("<path") && picture.contains("<rect") && picture.contains("viewBox"), "{picture}");
        assert!(svg("<math><mrow><mo>(</mo><mtable><mtr><mtd><mn>1</mn></mtd></mtr><mtr><mtd><mn>2</mn></mtd></mtr></mtable><mo>)</mo></mrow></math>").unwrap().contains("<path"));
        assert!(svg("<math></math>").is_err());
    }

    /// Writes sample pictures to SCANMASTER_MATH_SAMPLES, to be looked at.
    #[test]
    #[ignore]
    fn write_equation_samples() {
        let Ok(dir) = std::env::var("SCANMASTER_MATH_SAMPLES") else { return };
        let samples = [
            "<math><mi>x</mi><mo>=</mo><mfrac><mrow><mo>-</mo><mi>b</mi><mo>\u{00B1}</mo><msqrt><msup><mi>b</mi><mn>2</mn></msup><mo>-</mo><mn>4</mn><mi>a</mi><mi>c</mi></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></math>",
            "<math><munderover><mo>\u{2211}</mo><mrow><mi>n</mi><mo>=</mo><mn>1</mn></mrow><mi>\u{221E}</mi></munderover><mroot><msub><mi>a</mi><mi>n</mi></msub><mn>3</mn></mroot><mo>,</mo><mrow><mo>(</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mfrac><mn>1</mn><mn>2</mn></mfrac></mtd></mtr></mtable><mo>)</mo></mrow><mover><mi>AB</mi><mo>\u{2192}</mo></mover></math>",
        ];
        for (i, m) in samples.iter().enumerate() {
            std::fs::write(format!("{dir}/m{i}.svg"), svg(m).unwrap()).unwrap();
        }
    }
}
