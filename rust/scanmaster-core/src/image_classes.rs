//! Types of graphics and the prompts for describing each one (charts, maps,
//! equations, diagrams, photographs, ...): a short alt text and a long,
//! structured description per type, plus a default for unknown images.
//!
//! The taxonomy ships with ScanMaster (`resources/image_descriptions.json`);
//! an `image_descriptions.json` in the user's data folder replaces it, so the
//! types and prompts can be edited without a new version.

use serde::Deserialize;

/// The built-in taxonomy.
pub const DEFAULT_JSON: &str = include_str!("../resources/image_descriptions.json");

#[derive(Debug, Clone, Deserialize)]
pub struct DefaultDescription {
    pub short_prompt_text: String,
    pub long_prompt_text: String,
    #[serde(default)]
    pub prompt_suffix_text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImageClass {
    pub name: String,
    #[serde(default)]
    pub definition: String,
    #[serde(default)]
    pub short_description_prompt: String,
    #[serde(default)]
    pub long_description_prompt: String,
    #[serde(default)]
    pub description_guidance: String,
    #[serde(default)]
    pub sub_classes: Vec<ImageClass>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImageDescriptions {
    pub default_image_description: DefaultDescription,
    #[serde(default)]
    pub image_classes: Vec<ImageClass>,
    /// Cataloguing prompts: title, authors, subject, publisher, isbn,
    /// publication_date, keywords, language (keys end in `_prompt`).
    #[serde(default)]
    pub metadata_prompts: std::collections::BTreeMap<String, String>,
    /// Page-to-Markdown prompt that also marks each figure's position, so
    /// figures can be cut out of the page picture.
    #[serde(default)]
    pub pdf_claude_conversion_prompt: String,
    /// Plain PDF-to-Markdown prompt.
    #[serde(default)]
    pub pdf_gemini_conversion_prompt: String,
}

/// One entry of the flattened tree: its path ("Chart > Bar chart") and the class.
pub struct Entry<'a> {
    pub path: String,
    pub depth: usize,
    pub class: &'a ImageClass,
}

/// Short alt text or long structured description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Length {
    Short,
    Long,
}

impl ImageDescriptions {
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("image_descriptions.json could not be read: {e}"))
    }

    /// The built-in taxonomy.
    pub fn builtin() -> Self {
        Self::parse(DEFAULT_JSON).expect("the built-in image_descriptions.json is valid")
    }

    /// Every class, parents before their sub-classes, in file order.
    pub fn entries(&self) -> Vec<Entry<'_>> {
        fn walk<'a>(classes: &'a [ImageClass], parent: &str, depth: usize, out: &mut Vec<Entry<'a>>) {
            for c in classes {
                let path = if parent.is_empty() { c.name.clone() } else { format!("{parent} > {}", c.name) };
                out.push(Entry { path: path.clone(), depth, class: c });
                walk(&c.sub_classes, &path, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.image_classes, "", 0, &mut out);
        out
    }

    /// The cataloguing prompt for `field` ("title", "authors", "subject",
    /// "publisher", "isbn", "publication_date", "keywords", "language").
    pub fn metadata_prompt(&self, field: &str) -> Option<&str> {
        self.metadata_prompts.get(&format!("{field}_prompt")).map(String::as_str).filter(|p| !p.trim().is_empty())
    }

    /// The class with this path ("Chart > Bar chart") or, failing that, name.
    pub fn find(&self, path_or_name: &str) -> Option<Entry<'_>> {
        let wanted = path_or_name.trim();
        let entries = self.entries();
        let pos = entries
            .iter()
            .position(|e| e.path.eq_ignore_ascii_case(wanted))
            .or_else(|| entries.iter().position(|e| e.class.name.eq_ignore_ascii_case(wanted)))?;
        entries.into_iter().nth(pos)
    }

    /// The prompt to describe an image of `class` (None = unknown type), with
    /// the general suffix and any extra instructions.
    pub fn description_prompt(&self, class: Option<&ImageClass>, length: Length, extra: &str) -> String {
        let base = match (class, length) {
            (Some(c), Length::Short) if !c.short_description_prompt.trim().is_empty() => c.short_description_prompt.clone(),
            (Some(c), Length::Long) if !c.long_description_prompt.trim().is_empty() => c.long_description_prompt.clone(),
            (_, Length::Short) => self.default_image_description.short_prompt_text.clone(),
            (_, Length::Long) => self.default_image_description.long_prompt_text.clone(),
        };
        let mut prompt = base;
        if let Some(c) = class {
            if !c.description_guidance.trim().is_empty() {
                prompt.push_str("\n\nGuidance for this type of image: ");
                prompt.push_str(c.description_guidance.trim());
            }
        }
        if !self.default_image_description.prompt_suffix_text.trim().is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(self.default_image_description.prompt_suffix_text.trim());
        }
        if !extra.trim().is_empty() {
            prompt.push_str("\n\nAdditional instructions: ");
            prompt.push_str(extra.trim());
        }
        prompt
    }

    /// Asks a model which type an image is: every type with its definition,
    /// answer with the exact type path or "Unknown".
    pub fn classification_prompt(&self) -> String {
        let mut prompt = String::from(
            "Classify this image. Choose the single most specific type from the list below that fits it. \
             Reply with the type exactly as written (for example \"Chart > Bar chart\") and nothing else. \
             If none fits, reply \"Unknown\".\n\nTypes:\n",
        );
        for e in self.entries() {
            prompt.push_str(&format!("{}- {}: {}\n", "  ".repeat(e.depth), e.path, e.class.definition.trim()));
        }
        prompt
    }

    /// The type a classification reply names: an exact path, else the most
    /// specific (longest) path or name it contains.
    pub fn parse_classification(&self, reply: &str) -> Option<Entry<'_>> {
        let r = reply.trim().trim_matches(|c: char| c == '"' || c == '\'' || c == '.' || c == '*' || c == '`').trim();
        if r.is_empty() || r.eq_ignore_ascii_case("unknown") {
            return None;
        }
        if let Some(e) = self.find(r) {
            return Some(e);
        }
        let lower = r.to_lowercase();
        let entries = self.entries();
        let best = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| lower.contains(&e.path.to_lowercase()) || lower.contains(&e.class.name.to_lowercase()))
            .max_by_key(|(_, e)| (e.depth, e.class.name.len()))
            .map(|(i, _)| i)?;
        entries.into_iter().nth(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_taxonomy_loads_with_all_its_types() {
        let d = ImageDescriptions::builtin();
        let entries = d.entries();
        assert_eq!(entries.len(), 137);
        assert_eq!(d.image_classes.len(), 15);
        assert!(entries.iter().any(|e| e.path == "Chart > Bar chart"));
        assert!(entries.iter().any(|e| e.path == "Map > Urban map > City plan" && e.depth == 2));
    }

    #[test]
    fn prompts_use_the_type_then_the_suffix_and_extra_text() {
        let d = ImageDescriptions::builtin();
        let bar = d.find("Chart > Bar chart").unwrap();
        let short = d.description_prompt(Some(bar.class), Length::Short, "Mention the year.");
        assert!(short.contains("Identify this as a bar chart"));
        assert!(short.contains("high school textbook"));
        assert!(short.ends_with("Additional instructions: Mention the year."));
        let long = d.description_prompt(Some(bar.class), Length::Long, "");
        assert!(long.contains("markdown table"));
        let unknown = d.description_prompt(None, Length::Short, "");
        assert!(unknown.starts_with("Write concise alt text"));
    }

    #[test]
    fn metadata_and_conversion_prompts_load() {
        let d = ImageDescriptions::builtin();
        for f in ["title", "authors", "subject", "publisher", "isbn", "publication_date", "keywords", "language"] {
            assert!(d.metadata_prompt(f).is_some(), "{f}");
        }
        assert!(d.pdf_claude_conversion_prompt.contains("bbox_px"));
        assert!(!d.pdf_gemini_conversion_prompt.is_empty());
    }

    #[test]
    fn classification_replies_are_matched_to_types() {
        let d = ImageDescriptions::builtin();
        assert_eq!(d.parse_classification("Chart > Pie chart").unwrap().path, "Chart > Pie chart");
        assert_eq!(d.parse_classification("\"Bar chart\"").unwrap().path, "Chart > Bar chart");
        assert_eq!(d.parse_classification("This looks like a Venn diagram.").unwrap().class.name, "Venn diagram");
        assert!(d.parse_classification("Unknown").is_none());
        assert!(d.classification_prompt().contains("- Chart > Bar chart: Displays rectangular bars"));
    }
}
