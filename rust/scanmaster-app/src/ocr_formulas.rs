//! Local page analysis with equation recognition: PP-DocLayout finds the
//! text, headings, formulas and equation numbers on a page image, PP-OCR reads
//! the text and PP-FormulaNet turns each formula into LaTeX, all through
//! `oar-ocr` and ONNX Runtime on this computer (nothing is sent anywhere).
//! The result is Markdown with `$...$` / `$$...$$`, which the importer already
//! turns into real equations (`scanmaster_core::markdown`).
//!
//! The models (about 260 MB) are fetched on first use into the same cache as
//! the PaddleOCR models (`ocr_paddle`), pinned by size and SHA-256.

use std::cell::RefCell;

use oar_ocr::domain::structure::{LayoutElement, LayoutElementType};
use oar_ocr::domain::text_region::TextRegion;
use oar_ocr::oarocr::{OARStructure, OARStructureBuilder};

const LAYOUT_MODEL: &str = "pp-doclayout-m.onnx";
const FORMULA_MODEL: &str = "pp-formulanet-s.onnx";
const TOKENIZER: &str = "unimernet_tokenizer.json";

/// Text shown where a formula was found but could not be read reliably.
const UNREADABLE: &str = "[An equation here could not be read]";

thread_local! {
    static PIPELINE: RefCell<Option<(String, OARStructure)>> = const { RefCell::new(None) };
}

fn build_pipeline(lang: &str) -> Result<OARStructure, String> {
    let (det, rec, dict) = crate::ocr_paddle::models_for(lang)?;
    let layout = crate::ocr_paddle::ensure_cached_model(LAYOUT_MODEL)?;
    let formula = crate::ocr_paddle::ensure_cached_model(FORMULA_MODEL)?;
    let tokenizer = crate::ocr_paddle::ensure_cached_model(TOKENIZER)?;
    OARStructureBuilder::new(layout)
        .layout_model_name("pp-doclayout-m")
        .with_formula_recognition(formula, tokenizer, "pp_formulanet")
        .with_ocr(det, rec, dict)
        .build()
        .map_err(|e| format!("failed to build the equation recognition pipeline: {e}"))
}

/// Whether every model file this needs is already on this computer.
pub fn is_installed() -> bool {
    [LAYOUT_MODEL, FORMULA_MODEL, TOKENIZER].iter().all(|f| crate::ocr_paddle::model_is_cached(f))
}

/// One page image to Markdown, with its equations as LaTeX.
pub fn recognize_markdown(png: &[u8], lang: &str) -> Result<String, String> {
    let img = image::load_from_memory(png).map_err(|e| format!("failed to decode image: {e}"))?.to_rgb8();
    PIPELINE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_none_or(|(l, _)| l != lang) {
            *slot = Some((lang.to_string(), build_pipeline(lang)?));
        }
        let (_, pipeline) = slot.as_ref().expect("just built");
        let mut result = pipeline.predict_image(img).map_err(|e| format!("equation recognition failed: {e}"))?;
        let regions = result.text_regions.take().unwrap_or_default();
        tidy_elements(&mut result.layout_elements, &regions);
        Ok(drop_inline_copies(&result.to_markdown()))
    })
}

/// The page analysis sometimes writes a display equation twice, once as a
/// `$$...$$` block and once inside a line of text as `$...$`; the inline copy goes.
pub(crate) fn drop_inline_copies(md: &str) -> String {
    let parts: Vec<&str> = md.split("$$").collect();
    if parts.len() < 3 {
        return md.to_string();
    }
    let displayed: Vec<String> = parts
        .iter()
        .skip(1)
        .step_by(2)
        .map(|body| body.split(r" \qquad ").next().unwrap_or("").trim().to_string())
        .collect();
    let inline = regex::Regex::new(r"\$([^$
]+)\$ ?").expect("static regex is valid");
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i % 2 == 1 {
            out.push_str("$$");
            out.push_str(part);
            out.push_str("$$");
        } else {
            out.push_str(&inline.replace_all(part, |c: &regex::Captures| {
                if displayed.iter().any(|d| d == c[1].trim()) { String::new() } else { c[0].to_string() }
            }));
        }
    }
    out
}

/// Whether recognised LaTeX can be trusted: a model that loses its way writes a
/// long run of repeated fragments, and a formula ScanMaster itself cannot parse
/// would only become junk in the document.
pub(crate) fn plausible_latex(latex: &str) -> bool {
    let latex = latex.trim();
    if latex.is_empty() || latex.chars().count() > 900 {
        return false;
    }
    let mut depth = 0i32;
    for c in latex.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    if depth != 0 || latex.matches("\\!").count() >= 6 {
        return false;
    }
    let chars: Vec<char> = latex.chars().collect();
    if chars.windows(6).any(|w| w.iter().all(|c| *c == w[0]) && !w[0].is_alphanumeric() && w[0] != ' ') {
        return false;
    }
    scanmaster_core::math::latex_to_mathml(latex, true).is_ok()
}

fn vertical_overlap(a: &LayoutElement, b: &LayoutElement) -> f32 {
    let top = a.bbox.y_min().max(b.bbox.y_min());
    let bottom = a.bbox.y_max().min(b.bbox.y_max());
    let smaller = (a.bbox.y_max() - a.bbox.y_min()).min(b.bbox.y_max() - b.bbox.y_min()).max(1.0);
    ((bottom - top) / smaller).max(0.0)
}

/// The equation number ("(4)", "(1a)") the OCR read inside `element`'s box, if it reads like one.
fn number_in(element: &LayoutElement, regions: &[TextRegion]) -> Option<String> {
    let mut text = element.text.clone().unwrap_or_default();
    if text.trim().is_empty() {
        text = regions
            .iter()
            .filter(|r| r.bounding_box.ioa(&element.bbox) >= 0.4)
            .filter_map(|r| r.text.as_deref())
            .collect::<Vec<_>>()
            .join("");
    }
    clean_number(&text)
}

/// "(1a)" as the formula model writes it: `(1\mathbf{a})`, `\mathrm{b}_{},,^,` and the like.
/// Only a result that reads clearly as a number is returned; a wrong equation number would
/// mislead more than a missing one.
pub(crate) fn clean_number(text: &str) -> Option<String> {
    let mut t = text.replace('$', "");
    for wrapper in [r"\mathrm", r"\mathbf", r"\mathit", r"\textbf", r"\text"] {
        t = t.replace(wrapper, "");
    }
    let has_paren = t.contains('(') || t.contains(')');
    let t: String = t.chars().filter(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | '\\' | '_' | '^')).collect();
    let t = t.trim_end_matches(',');
    let inner = t.trim_matches(|c| c == '(' || c == ')');
    let letter_suffix = inner.chars().count() >= 2 && inner.chars().last().is_some_and(|c| c.is_ascii_alphabetic());
    let valid = !inner.is_empty()
        && inner.chars().next().is_some_and(|c| c.is_ascii_digit())
        && inner.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
        && inner.chars().count() <= 5
        && (has_paren || letter_suffix);
    valid.then(|| format!("({inner})"))
}

/// Cleans up what the layout model found before it is written as Markdown:
/// - a formula that cannot be trusted becomes a plain note, except a very small
///   one beside another formula, which is really its equation number (the
///   model often takes "(1a)" for a formula);
/// - each equation number is written after the equation on its line, as the
///   layout model finds numbers separately and Markdown output drops them.
pub(crate) fn tidy_elements(elements: &mut [LayoutElement], regions: &[TextRegion]) {
    let page_width = elements.iter().map(|e| e.bbox.x_max()).fold(1.0f32, f32::max);
    let mut numbers: Vec<(usize, String)> = Vec::new();
    for i in 0..elements.len() {
        match elements[i].element_type {
            LayoutElementType::Formula => {
                let latex = elements[i].text.as_deref().unwrap_or("").trim().trim_matches('$').to_string();
                if latex.is_empty() {
                    continue; // an inline formula already written into its line of text
                }
                if plausible_latex(&latex) {
                    elements[i].text = Some(latex);
                    continue;
                }
                let small = elements[i].bbox.x_max() - elements[i].bbox.x_min() < page_width * 0.08;
                match number_in(&elements[i], regions).filter(|_| small) {
                    Some(n) => {
                        numbers.push((i, n));
                        elements[i].element_type = LayoutElementType::Number;
                    }
                    None if small => elements[i].element_type = LayoutElementType::Number,
                    None => {
                        // Often the same equation was also read, well, as a second box.
                        let twin = (0..elements.len()).any(|j| {
                            j != i
                                && elements[j].element_type == LayoutElementType::Formula
                                && elements[j].text.as_deref().is_some_and(|t| plausible_latex(t.trim().trim_matches('$')))
                                && (elements[j].bbox.ioa(&elements[i].bbox) > 0.5 || elements[i].bbox.ioa(&elements[j].bbox) > 0.5)
                        });
                        if twin {
                            elements[i].element_type = LayoutElementType::Number;
                        } else {
                            elements[i].element_type = LayoutElementType::Text;
                            elements[i].text = Some(UNREADABLE.to_string());
                        }
                    }
                }
            }
            LayoutElementType::FormulaNumber => {
                if let Some(n) = number_in(&elements[i], regions) {
                    numbers.push((i, n));
                }
            }
            _ => {}
        }
    }
    for (ni, number) in numbers {
        let target = (0..elements.len())
            .filter(|&i| elements[i].element_type == LayoutElementType::Formula)
            .filter(|&i| elements[i].text.as_deref().is_some_and(|t| t.contains('=') || t.contains('\\')))
            .filter(|&i| elements[i].bbox.x_max() <= elements[ni].bbox.x_max() && vertical_overlap(&elements[i], &elements[ni]) >= 0.4)
            .max_by(|&a, &b| elements[a].bbox.x_max().total_cmp(&elements[b].bbox.x_max()));
        if let Some(i) = target {
            let latex = elements[i].text.clone().unwrap_or_default();
            elements[i].text = Some(format!(r"{latex} \qquad {number}"));
        } else {
            // Nothing to attach it to: keep the number as plain text.
            elements[ni].element_type = LayoutElementType::Text;
            elements[ni].text = Some(number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inline_copy_of_a_display_equation_is_dropped() {
        let md = r"Text $x=1$ more

$$x=1 \qquad (2)$$

and $y=2$ stays";
        assert_eq!(
            drop_inline_copies(md),
            r"Text more

$$x=1 \qquad (2)$$

and $y=2$ stays"
        );
    }

    #[test]
    fn equation_numbers_are_read_back_from_the_formula_models_latex() {
        assert_eq!(clean_number(r"$$(1\mathbf{c})$$").as_deref(), Some("(1c)"));
        assert_eq!(clean_number(r"$$ 1\mathrm{b}_{},,^,$$").as_deref(), Some("(1b)"));
        assert_eq!(clean_number("(4)").as_deref(), Some("(4)"));
        assert_eq!(clean_number(r"$$(1\mathrm{d},$$").as_deref(), Some("(1d)"));
        assert_eq!(clean_number("$$^3,$$"), None);
        assert_eq!(clean_number("(4, 4)"), None);
        assert_eq!(clean_number(""), None);
    }

    #[test]
    fn real_formulas_are_plausible_and_runaway_output_is_not() {
        assert!(plausible_latex(r"F C=\sum_{i=1}^{N}a_{i}P_{i}^{2}+b_{i}P_{i}+c_{i}"));
        assert!(plausible_latex(r"x=\frac{-b\pm\sqrt{b^{2}-4ac}}{2a}"));
        assert!(!plausible_latex(""));
        assert!(!plausible_latex(r"\begin{array}{c}{{\mathrm{Minimize}\,,,,,,,,,,,,,,,,,,,,,,,}}\\ {{L_{i}"));
        assert!(!plausible_latex(r"{{a}"));
        assert!(!plausible_latex(&"x+".repeat(600)));
    }

    /// Needs the models (downloaded on first use, about 260 MB) and a page image path in
    /// SCANMASTER_FORMULA_PAGE; run with `--ignored`.
    #[test]
    #[ignore]
    fn recognises_equations_on_a_real_page() {
        let path = std::env::var("SCANMASTER_FORMULA_PAGE").expect("SCANMASTER_FORMULA_PAGE");
        let png = std::fs::read(path).unwrap();
        let md = recognize_markdown(&png, "en").unwrap();
        println!("{md}");
        assert!(md.contains("\\sum"), "{md}");
    }
}
