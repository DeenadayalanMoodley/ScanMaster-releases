//! The accessibility checker: finds what would make a document hard to use
//! with a screen reader, or fail an accessibility check, before it is
//! saved or rendered.
//!
//! The rules are those of the checkers people already know, applied to the
//! document the editor holds, whichever format it will become:
//!
//! - **Word** - the Accessibility Checker (missing alternative text, no
//!   header row, hard-to-read hyperlink text, blank table rows, repeated
//!   blank characters, headings, low contrast) and WCAG 2.2.
//! - **PDF** - PDF/UA and the tagged-PDF requirements (a title, a language,
//!   alternative text, headings, table headers, pages that are only a
//!   picture).
//! - **EPUB** - EPUB Accessibility 1.1 and the Ace checker (title and
//!   language metadata, image alternatives, heading order, links that work,
//!   footnotes that resolve).
//! - **DAISY and NIMAS** - the DAISY accessibility guidelines and the
//!   Z39.86 / NIMAS requirements (title, creator and language metadata,
//!   navigation by heading, image alternatives, equations).
//! - **Web pages** - WCAG 2.2 level A and AA.
//! - **Audio and talking books** - what a listener meets: headings to move
//!   by, pictures that are described, capital-letter shouting.
//!
//! [`check`] takes the [`Document`] and a [`Target`] and returns the
//! [`Issue`]s that matter for that target, errors first, then in document
//! order. Every issue names its [`Rule`] (with the standards it comes from
//! and how to fix it) and says where it is ([`Locate`]) so the app can take
//! the user there.

use std::collections::HashMap;

use crate::{Block, BlockType, Document, Run};

/// How serious a problem is. `Error` ones fail the check in the standard
/// the rule comes from; `Warning` ones make the document harder to use;
/// `Tip` ones are good practice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
    Tip,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "Error",
            Severity::Warning => "Warning",
            Severity::Tip => "Tip",
        }
    }
}

/// What the document is going to become: which checker's rules apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Word,
    Pdf,
    Epub,
    Daisy,
    Web,
    Audio,
    /// A NIMAS book: the DAISY rules and what the NIMAC asks for.
    Nimas,
}

impl Target {
    pub const ALL: [Target; 7] = [Target::Word, Target::Pdf, Target::Epub, Target::Daisy, Target::Web, Target::Audio, Target::Nimas];

    /// The name shown in the list of targets.
    pub fn label(self) -> &'static str {
        match self {
            Target::Word => "Word document (Word Accessibility Checker, WCAG)",
            Target::Pdf => "PDF (PDF/UA)",
            Target::Epub => "EPUB (EPUB Accessibility 1.1, Ace)",
            Target::Daisy => "DAISY books (Z39.86)",
            Target::Nimas => "NIMAS book for the NIMAC",
            Target::Web => "Web page (WCAG 2.2)",
            Target::Audio => "Audio and talking books",
        }
    }

    /// The target a file with this extension (no dot, any case) is saved as,
    /// if there is a checker for it: `docx`, `doc`, `odt`, `rtf` (Word);
    /// `pdf`; `epub`; `opf` and `ncc.html` (DAISY and NIMAS); `html`, `htm`.
    pub fn for_file_name(name: &str) -> Option<Target> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with("ncc.html") {
            return Some(Target::Daisy);
        }
        match lower.rsplit_once('.')?.1 {
            "docx" | "doc" | "odt" | "rtf" => Some(Target::Word),
            "pdf" => Some(Target::Pdf),
            "epub" => Some(Target::Epub),
            "opf" => Some(Target::Daisy),
            "html" | "htm" => Some(Target::Web),
            _ => None,
        }
    }
}

/// One thing the checker looks for.
#[derive(Debug)]
pub struct Rule {
    pub id: &'static str,
    pub title: &'static str,
    /// How serious it is, for the targets not in `overrides`.
    pub severity: Severity,
    /// Targets for which the severity is different (a missing title is an
    /// error in a PDF or an EPUB, a warning in a Word document).
    pub overrides: &'static [(Target, Severity)],
    /// The targets the rule applies to.
    pub targets: &'static [Target],
    /// The standards and checkers it comes from.
    pub standards: &'static str,
    /// What to do about it.
    pub fix: &'static str,
}

impl Rule {
    pub fn severity_for(&self, target: Target) -> Severity {
        // A NIMAS book is a DAISY one for the rules they share.
        let target = if target == Target::Nimas { Target::Daisy } else { target };
        self.overrides.iter().find(|(t, _)| *t == target).map(|(_, s)| *s).unwrap_or(self.severity)
    }
}

use Severity::{Error, Tip, Warning};
use Target::{Audio, Daisy, Epub, Nimas, Pdf, Web, Word};

const EVERY: &[Target] = &[Word, Pdf, Epub, Daisy, Web, Audio];
const VISUAL: &[Target] = &[Word, Pdf, Epub, Daisy, Web];
const STRICT: &[(Target, Severity)] = &[(Pdf, Error), (Epub, Error), (Daisy, Error)];

/// Every rule the checker knows, in the order its problems are looked for.
pub static RULES: &[Rule] = &[
    Rule { id: "no-content", title: "The document is empty", severity: Error, overrides: &[], targets: EVERY,
        standards: "All checkers", fix: "Add some text before saving." },
    Rule { id: "missing-title", title: "The document has no title", severity: Warning, overrides: STRICT, targets: VISUAL,
        standards: "PDF/UA (title), EPUB (dc:title), DAISY (dc:Title), Word (document properties), WCAG 2.4.2",
        fix: "Give the document a title in File > Document Properties. It is the name a screen reader reads when the file opens." },
    Rule { id: "generic-title", title: "The title is a file name or a placeholder", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "WCAG 2.4.2, PDF/UA", fix: "Replace the title in File > Document Properties with one that says what the document is." },
    Rule { id: "missing-language", title: "The document has no language", severity: Warning, overrides: STRICT, targets: VISUAL,
        standards: "PDF/UA (language), EPUB (dc:language), DAISY (dc:Language), WCAG 3.1.1",
        fix: "Choose the document's language in File > Document Properties, so a screen reader uses the right voice." },
    Rule { id: "invalid-language", title: "The language is not a valid language tag", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "BCP 47, EPUB, PDF/UA", fix: "Use a tag such as en, en-GB, fr or zh-Hans in File > Document Properties." },
    Rule { id: "missing-author", title: "The document has no author", severity: Tip, overrides: &[(Daisy, Warning)], targets: &[Word, Epub, Daisy, Pdf],
        standards: "NIMAS and DAISY (dc:Creator), EPUB metadata, Word document properties",
        fix: "Fill in the author in File > Document Properties." },
    Rule { id: "page-image-only", title: "A page is only a picture, with no text", severity: Error, overrides: &[], targets: EVERY,
        standards: "PDF/UA, WCAG 1.4.5 (images of text), DAISY",
        fix: "Run OCR on the page (Scan > OCR) so there is text to read." },
    Rule { id: "missing-alt", title: "A picture has no alternative text", severity: Error, overrides: &[], targets: EVERY,
        standards: "WCAG 1.1.1, Word Accessibility Checker, PDF/UA, EPUB Accessibility 1.1, DAISY and NIMAS (img alt)",
        fix: "Describe the picture: Tools > Describe Image, or Describe All Images to have AI do them all. Give it a short description of what it shows." },
    Rule { id: "alt-generic", title: "A picture's alternative text is a file name or a placeholder", severity: Warning, overrides: &[], targets: EVERY,
        standards: "WCAG 1.1.1, Word Accessibility Checker, Ace (image-alt)",
        fix: "Replace it with a description of what the picture shows; \"image\" and \"IMG_0042.jpg\" tell the reader nothing." },
    Rule { id: "alt-too-long", title: "A picture's alternative text is very long", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "Ace, WCAG technique H37 and the DIAGRAM Center guidelines",
        fix: "Keep the alternative text short and put the long description in the text beside the picture." },
    Rule { id: "no-headings", title: "A long document has no headings", severity: Warning, overrides: &[], targets: EVERY,
        standards: "Word Accessibility Checker, PDF/UA, EPUB navigation, DAISY navigation, WCAG 2.4.1 and 1.3.1",
        fix: "Mark the chapter and section titles with a heading style so a reader can move between them." },
    Rule { id: "heading-start", title: "The first heading is not level 1", severity: Warning, overrides: &[], targets: EVERY,
        standards: "WCAG 1.3.1 and 2.4.6, PDF/UA, DAISY, EPUB (Ace heading-order)",
        fix: "Make the first heading a Heading 1 (Alt+1)." },
    Rule { id: "heading-skip", title: "A heading level is skipped", severity: Warning, overrides: &[], targets: EVERY,
        standards: "WCAG 1.3.1, PDF/UA, DAISY, EPUB (Ace heading-order), Word",
        fix: "Use the next level down: a Heading 3 straight after a Heading 1 should be a Heading 2." },
    Rule { id: "heading-empty", title: "A heading is empty", severity: Error, overrides: &[], targets: EVERY,
        standards: "WCAG 2.4.6, PDF/UA, EPUB (Ace empty-heading), DAISY, Word",
        fix: "Type the heading's text, or change the empty paragraph back to Normal." },
    Rule { id: "heading-long", title: "A heading is a whole paragraph", severity: Tip, overrides: &[], targets: EVERY,
        standards: "WCAG 2.4.6, DAISY", fix: "Headings should be short. If this is a paragraph, change it to Normal." },
    Rule { id: "fake-heading", title: "A paragraph looks like a heading but is not one", severity: Tip, overrides: &[], targets: EVERY,
        standards: "Word Accessibility Checker guidance, WCAG 1.3.1, PDF/UA",
        fix: "Give it a real heading style (Alt+1 to Alt+6) rather than bold or large text, so screen readers can find it." },
    Rule { id: "table-no-header", title: "A table has no header row", severity: Error, overrides: &[], targets: VISUAL,
        standards: "WCAG 1.3.1, Word Accessibility Checker, PDF/UA (TH cells), EPUB (Ace), DAISY",
        fix: "Put the cursor in the table and turn on its header row (Format > Table > Header Row), so a screen reader says each column's heading." },
    Rule { id: "table-empty-header", title: "A table's header row has an empty cell", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "WCAG 1.3.1, PDF/UA, Ace", fix: "Give every column a heading." },
    Rule { id: "table-irregular", title: "A table's rows have different numbers of cells", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker (merged and split cells), PDF/UA, WCAG 1.3.1",
        fix: "Make every row the same length: a screen reader can only move around a regular grid." },
    Rule { id: "table-blank-line", title: "A table has a blank row or column", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker (blank cells used for formatting)",
        fix: "Delete the blank row or column; do not use empty cells for spacing." },
    Rule { id: "table-nested", title: "A table is inside another table", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker, PDF/UA", fix: "Split it into separate tables." },
    Rule { id: "link-empty", title: "A link has no text or no address", severity: Error, overrides: &[], targets: VISUAL,
        standards: "WCAG 2.4.4, Word Accessibility Checker, PDF/UA", fix: "Give the link some text and an address (Insert > Hyperlink)." },
    Rule { id: "link-generic", title: "A link's text does not say where it goes", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "WCAG 2.4.4, Word Accessibility Checker (hyperlink text)",
        fix: "Make the text describe the destination: \"the ScanMaster user guide\" rather than \"click here\"." },
    Rule { id: "link-url", title: "A link's text is a web address", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker, WCAG 2.4.4 (advisory)",
        fix: "Use the name of the page as the link text; a screen reader spells out a web address letter by letter." },
    Rule { id: "link-broken", title: "A link points to a bookmark that does not exist", severity: Error, overrides: &[], targets: VISUAL,
        standards: "EPUB (broken internal links), WCAG 2.4.4, PDF/UA", fix: "Add the bookmark (Insert > Bookmark) or correct the link." },
    Rule { id: "note-missing", title: "A footnote marker has no footnote", severity: Error, overrides: &[], targets: VISUAL,
        standards: "EPUB (noteref targets), Word, DAISY (noteref)", fix: "Delete the marker or add the footnote text (Insert > Footnote)." },
    Rule { id: "note-empty", title: "A footnote is empty", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "EPUB, Word, DAISY", fix: "Type the footnote's text or delete the footnote." },
    Rule { id: "contrast", title: "The text colour is hard to read against its background", severity: Warning, overrides: &[], targets: VISUAL,
        standards: "WCAG 1.4.3 (contrast 4.5:1, or 3:1 for large text), Word Accessibility Checker",
        fix: "Choose a darker colour for the text, or a lighter highlight, so the contrast is at least 4.5 to 1." },
    Rule { id: "small-text", title: "The text is very small", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "Large-print and low-vision guidance (WCAG 1.4.4), Word Accessibility Checker (advisory)",
        fix: "Use 11 points or larger; readers can enlarge text, but small print is harder for people with low vision." },
    Rule { id: "layout-spaces", title: "Spaces are used to lay out the text", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker (repeated blank characters), WCAG 1.3.2",
        fix: "Use indents, tab stops or a table instead of repeated spaces: a screen reader reads each one out." },
    Rule { id: "empty-paragraphs", title: "Empty paragraphs are used for spacing", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker (repeated blank characters), WCAG 1.3.2",
        fix: "Delete the extra empty paragraphs and set space before or after (Format > Paragraph) instead." },
    Rule { id: "fake-list", title: "A list is typed by hand", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "Word Accessibility Checker guidance, WCAG 1.3.1, PDF/UA (L, LI)",
        fix: "Use the bulleted or numbered list buttons, so a screen reader announces a list and how many items it has." },
    Rule { id: "all-caps", title: "A long passage is in capital letters", severity: Tip, overrides: &[], targets: EVERY,
        standards: "WCAG 3.1.5 (advisory), plain-language and dyslexia guidance",
        fix: "Write it in normal case: capitals are harder to read, and some screen readers and voices spell them out." },
    Rule { id: "justified-text", title: "The text is justified", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "WCAG 1.4.8 (advisory), dyslexia and low-vision guidance",
        fix: "Align the text to the left: the uneven gaps in justified text make it harder to read." },
    Rule { id: "underline-text", title: "Text is underlined that is not a link", severity: Tip, overrides: &[], targets: VISUAL,
        standards: "WCAG 1.4.1 and 1.3.3 (advisory)", fix: "Use bold or italic for emphasis; underlined text looks like a link." },
    Rule { id: "unresolved-comments", title: "The document has unresolved comments", severity: Tip, overrides: &[], targets: &[Word, Epub, Web],
        standards: "Word Document Inspector", fix: "Resolve or delete the comments (Review > Manage Comments) before sharing the document." },
    Rule { id: "nimas-missing", title: "NIMAS details are missing", severity: Error, overrides: &[], targets: &[Nimas],
        standards: "NIMAS 1.1 and the NIMAC Metadata Guidelines", fix: "Fill them in under File > NIMAS Book Details." },
    Rule { id: "nimas-picture", title: "A picture or equation may not meet NIMAS", severity: Warning, overrides: &[], targets: &[Nimas],
        standards: "NIMAS 1.1 (pictures at 300 dpi with alternative text; MathML with a picture of each equation)",
        fix: "Replace the picture with a sharper scan, or describe it, before you send the book." },
];

/// Where in the document a problem is, so the editor can go there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locate {
    /// The paragraph that starts with this text: the `nth` such paragraph
    /// (0-based) counting from the top of the document.
    Text { snippet: String, nth: usize },
    /// The `nth` picture (0-based).
    Image(usize),
    /// The `nth` table (0-based).
    Table(usize),
    /// The whole document: there is nowhere to go.
    Document,
}

/// One problem found.
#[derive(Debug, Clone)]
pub struct Issue {
    pub rule: &'static Rule,
    pub severity: Severity,
    pub message: String,
    pub locate: Locate,
}

/// Looks at `doc` with the rules of `target`.
pub fn check(doc: &Document, target: Target) -> Vec<Issue> {
    let mut c = Checker { doc, target, issues: Vec::new(), seen: HashMap::new(), images: 0, tables: 0, justified: Vec::new(), underlined: Vec::new(), };
    c.run();
    let mut issues = c.issues;
    // At most 25 of each rule: a scan with a hundred undescribed pictures is
    // one problem to fix, not a hundred lines to read.
    let mut counts: HashMap<&str, usize> = HashMap::new();
    let mut kept = Vec::new();
    let mut extra: Vec<(&'static Rule, usize)> = Vec::new();
    for issue in issues.drain(..) {
        let n = counts.entry(issue.rule.id).or_insert(0);
        *n += 1;
        if *n <= 25 {
            kept.push(issue);
        } else if let Some(e) = extra.iter_mut().find(|(r, _)| r.id == issue.rule.id) {
            e.1 += 1;
        } else {
            extra.push((issue.rule, 1));
        }
    }
    for (rule, n) in extra {
        kept.push(Issue {
            rule,
            severity: rule.severity_for(target),
            message: format!("...and {n} more like this: {}.", rule.title.to_lowercase()),
            locate: Locate::Document,
        });
    }
    kept.sort_by_key(|i| i.severity);
    kept
}

/// A short account of what `check` found, for a message box or a status line.
pub fn summary(issues: &[Issue]) -> String {
    if issues.is_empty() {
        return "No accessibility problems found.".to_string();
    }
    let count = |s: Severity| issues.iter().filter(|i| i.severity == s).count();
    let (e, w, t) = (count(Severity::Error), count(Severity::Warning), count(Severity::Tip));
    let mut parts = Vec::new();
    if e > 0 {
        parts.push(format!("{e} error{}", if e == 1 { "" } else { "s" }));
    }
    if w > 0 {
        parts.push(format!("{w} warning{}", if w == 1 { "" } else { "s" }));
    }
    if t > 0 {
        parts.push(format!("{t} tip{}", if t == 1 { "" } else { "s" }));
    }
    parts.join(", ")
}

// ---------------------------------------------------------------------------

struct Checker<'a> {
    doc: &'a Document,
    target: Target,
    issues: Vec<Issue>,
    /// How many paragraphs starting with each snippet have been passed, so a
    /// repeated opening is found at the right place.
    seen: HashMap<String, usize>,
    images: usize,
    tables: usize,
    justified: Vec<Locate>,
    underlined: Vec<Locate>,
}

fn rule(id: &str) -> &'static Rule {
    RULES.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no accessibility rule called {id}"))
}

fn text_of(b: &Block) -> String {
    if b.block_kind == BlockType::Image {
        return String::new();
    }
    b.runs.iter().filter(|r| r.note_ref.is_none()).map(|r| r.text.as_str()).collect()
}

fn snippet_of(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().take(40).collect())
}

fn heading_level(b: &Block) -> Option<i32> {
    if b.block_kind == BlockType::Heading {
        return Some(b.level.clamp(1, 6));
    }
    let n = b.style.strip_prefix("Heading ")?.trim().parse::<i32>().ok()?;
    (1..=6).contains(&n).then_some(n)
}

fn quoted(text: &str) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 50 {
        format!("\"{}...\"", t.chars().take(50).collect::<String>())
    } else {
        format!("\"{t}\"")
    }
}

impl Checker<'_> {
    fn applies(&self, id: &str) -> bool {
        let targets = rule(id).targets;
        targets.contains(&self.target) || (self.target == Nimas && targets.contains(&Daisy))
    }

    fn add(&mut self, id: &str, message: String, locate: Locate) {
        if self.applies(id) {
            let r = rule(id);
            self.issues.push(Issue { rule: r, severity: r.severity_for(self.target), message, locate });
        }
    }

    fn run(&mut self) {
        self.metadata();

        // Everything in the text, in order.
        let mut last_level: Option<i32> = None;
        let mut headings = 0;
        let mut text_blocks = 0usize;
        let mut text_chars = 0usize;
        let mut has_pictures = false;
        let doc = self.doc;
        for (pi, page) in doc.pages.iter().enumerate() {
            let page_text = page.blocks.iter().any(|b| !text_of(b).trim().is_empty() || b.table_rows.is_some());
            if page.image_path.is_some() && !page_text {
                self.add("page-image-only", format!("Page {} is only a picture; it has no text to read.", pi + 1), Locate::Document);
            }
            let mut blank_run = 0;
            let mut blank_after: Option<Locate> = None;
            for (bi, b) in page.blocks.iter().enumerate() {
                let text = text_of(b);
                let plain = text.trim();
                // Where it is, and which paragraph with this opening it is.
                let locate = match b.block_kind {
                    BlockType::Image => Locate::Image(self.images),
                    BlockType::Table => Locate::Table(self.tables),
                    _ => match snippet_of(&text) {
                        Some(s) => {
                            let n = self.seen.entry(s.clone()).or_insert(0);
                            let nth = *n;
                            *n += 1;
                            Locate::Text { snippet: s, nth }
                        }
                        None => Locate::Document,
                    },
                };
                if !plain.is_empty() || b.block_kind == BlockType::Image {
                    text_chars += plain.chars().count();
                    if !plain.is_empty() {
                        text_blocks += 1;
                    }
                }

                // Blank paragraphs used as spacing.
                let is_blank = matches!(b.block_kind, BlockType::Paragraph) && plain.is_empty() && b.runs.iter().all(|r| r.math.is_none());
                if is_blank {
                    blank_run += 1;
                    if blank_run == 2 {
                        let at = blank_after.clone().unwrap_or(Locate::Document);
                        self.add("empty-paragraphs", "Two or more empty paragraphs in a row are used for spacing.".to_string(), at);
                    }
                } else {
                    blank_run = 0;
                    blank_after = match &locate {
                        Locate::Text { .. } => Some(locate.clone()),
                        _ => None,
                    };
                }

                // Headings.
                if let Some(level) = heading_level(b) {
                    headings += 1;
                    if plain.is_empty() {
                        self.add("heading-empty", format!("A level {level} heading is empty."), locate.clone());
                    } else if plain.chars().count() > 150 {
                        self.add("heading-long", format!("The heading {} is {} characters long: is it a paragraph marked as a heading?", quoted(plain), plain.chars().count()), locate.clone());
                    }
                    match last_level {
                        None if level > 1 => self.add("heading-start", format!("The first heading, {}, is level {level}; the document should start at level 1.", quoted(plain)), locate.clone()),
                        Some(prev) if level > prev + 1 => self.add(
                            "heading-skip",
                            format!("The heading {} is level {level} straight after a level {prev} heading: level {} is skipped.", quoted(plain), prev + 1),
                            locate.clone(),
                        ),
                        _ => {}
                    }
                    last_level = Some(level);
                } else if self.fake_heading(b, plain, page.blocks.get(bi + 1)) {
                    self.add("fake-heading", format!("{} looks like a heading (it is short and bold or large) but its style is {}.", quoted(plain), b.style), locate.clone());
                }

                // Hand-typed lists.
                if b.block_kind == BlockType::Paragraph && b.style.eq_ignore_ascii_case("Normal") {
                    if let Some(marker) = hand_typed_marker(plain) {
                        self.add("fake-list", format!("{} starts with \"{marker}\" typed by hand rather than a list.", quoted(plain)), locate.clone());
                    }
                }

                has_pictures |= b.block_kind == BlockType::Image;
                self.block_common(b, &text, &locate);
                if b.block_kind == BlockType::Image {
                    self.images += 1;
                }
                if b.block_kind == BlockType::Table {
                    self.table(b, &locate, false);
                    self.tables += 1;
                }
            }
        }
        let _ = has_pictures;

        // Whole-document findings.
        let nothing = text_chars == 0 && self.images == 0 && self.tables == 0;
        if nothing {
            self.add("no-content", "The document has no text.".to_string(), Locate::Document);
        } else if headings == 0 && (text_blocks >= 20 || text_chars >= 2500) {
            self.add("no-headings", format!("The document has {text_blocks} paragraphs but no headings, so a reader cannot move through it by heading."), Locate::Document);
        }
        if let Some(first) = self.justified.first().cloned() {
            let n = self.justified.len();
            if n >= 3 {
                self.add("justified-text", format!("{n} paragraphs are justified."), first);
            }
        }
        if let Some(first) = self.underlined.first().cloned() {
            let n = self.underlined.len();
            self.add("underline-text", format!("Text that is not a link is underlined in {n} place{}.", if n == 1 { "" } else { "s" }), first);
        }
        if self.target == Nimas {
            for what in crate::nimas::missing(self.doc) {
                self.add("nimas-missing", format!("Missing: {what}"), Locate::Document);
            }
            for what in crate::nimas::warnings(self.doc) {
                self.add("nimas-picture", what, Locate::Document);
            }
        }
        self.notes();
        let open = doc.comments.iter().filter(|c| !c.resolved).count();
        if open > 0 {
            self.add("unresolved-comments", format!("The document has {open} comment{} that {} not resolved.", if open == 1 { "" } else { "s" }, if open == 1 { "is" } else { "are" }), Locate::Document);
        }
    }

    fn metadata(&mut self) {
        let m = &self.doc.metadata;
        let title = m.title.trim().to_string();
        if title.is_empty() {
            self.add("missing-title", "The document has no title.".to_string(), Locate::Document);
        } else {
            let lower = title.to_lowercase();
            let generic = lower.starts_with("untitled")
                || lower.starts_with("document")
                    && lower.trim_start_matches("document").trim().chars().all(|c| c.is_ascii_digit())
                || lower.starts_with("new document")
                || [".docx", ".doc", ".pdf", ".odt", ".rtf", ".txt", ".html", ".htm", ".epub", ".smdx", ".png", ".jpg", ".jpeg", ".tif", ".tiff"].iter().any(|e| lower.ends_with(e));
            if generic {
                self.add("generic-title", format!("The title, \"{title}\", looks like a file name or a placeholder."), Locate::Document);
            }
        }
        let lang = m.lang.trim().to_string();
        if lang.is_empty() {
            self.add("missing-language", "The document has no language set.".to_string(), Locate::Document);
        } else if !valid_language_tag(&lang) {
            self.add("invalid-language", format!("\"{lang}\" is not a valid language tag."), Locate::Document);
        }
        if m.author.trim().is_empty() {
            self.add("missing-author", "The document has no author.".to_string(), Locate::Document);
        }
    }

    fn fake_heading(&self, b: &Block, plain: &str, next: Option<&Block>) -> bool {
        if b.block_kind != BlockType::Paragraph || !b.style.eq_ignore_ascii_case("Normal") || plain.is_empty() || plain.chars().count() > 80 {
            return false;
        }
        if plain.ends_with(['.', ',', ';', ':', '!']) {
            return false;
        }
        let runs: Vec<&Run> = b.runs.iter().filter(|r| !r.text.trim().is_empty()).collect();
        if runs.is_empty() || runs.iter().any(|r| r.link.is_some() || r.math.is_some()) {
            return false;
        }
        let bold = runs.iter().all(|r| r.bold);
        let large = runs.iter().all(|r| r.font_size.is_some_and(|s| s >= 28));
        if !(bold || large) {
            return false;
        }
        // Something follows it for it to be a title of.
        next.is_some_and(|n| matches!(n.block_kind, BlockType::Paragraph | BlockType::List | BlockType::Quote) && !text_of(n).trim().is_empty() && heading_level(n).is_none())
    }

    /// The rules for the text and formatting of any block (also one in a table cell).
    fn block_common(&mut self, b: &Block, text: &str, locate: &Locate) {
        if b.block_kind == BlockType::Image {
            self.image(b, locate);
            return;
        }
        if b.alignment == "justify" && !text.trim().is_empty() {
            self.justified.push(locate.clone());
        }
        // Capitals.
        let letters = text.chars().filter(|c| c.is_alphabetic()).count();
        if letters >= 30 && !text.chars().any(|c| c.is_lowercase()) && heading_level(b).is_none() {
            self.add("all-caps", format!("{} is all in capital letters.", quoted(text)), locate.clone());
        }
        // Spaces.
        if has_layout_spaces(text) {
            self.add("layout-spaces", format!("{} has several spaces in a row used for layout.", quoted(text)), locate.clone());
        }
        // Runs.
        let mut small = false;
        let mut contrast_msg: Option<String> = None;
        let mut underlined = false;
        let mut i = 0;
        while i < b.runs.len() {
            let r = &b.runs[i];
            // A link is every run in a row that has the same address.
            if let Some(addr) = &r.link {
                let mut j = i;
                let mut link_text = String::new();
                while j < b.runs.len() && b.runs[j].link.as_ref() == Some(addr) {
                    link_text.push_str(&b.runs[j].text);
                    j += 1;
                }
                self.link(addr, &link_text, locate);
                i = j;
                continue;
            }
            if !r.text.trim().is_empty() {
                if r.font_size.is_some_and(|s| s < 18) {
                    small = true;
                }
                if r.underline && r.math.is_none() {
                    underlined = true;
                }
                if contrast_msg.is_none() {
                    if let Some((ratio, need)) = contrast_of(r) {
                        if ratio < need {
                            contrast_msg = Some(format!("The text {} has a contrast of {:.1} to 1; {:.1} to 1 is needed.", quoted(&r.text), ratio, need));
                        }
                    }
                }
            }
            i += 1;
        }
        if small {
            self.add("small-text", format!("{} is smaller than 9 points.", quoted(text)), locate.clone());
        }
        if let Some(m) = contrast_msg {
            self.add("contrast", m, locate.clone());
        }
        if underlined {
            self.underlined.push(locate.clone());
        }
    }

    fn image(&mut self, b: &Block, locate: &Locate) {
        let n = self.images + 1;
        // Marked decorative: it is meant to have no description.
        if crate::picture_purpose::of(b) == crate::picture_purpose::Purpose::Decorative {
            return;
        }
        let alt = b.image_alt.as_deref().unwrap_or("").trim();
        if alt.is_empty() {
            let kind = match crate::picture_purpose::of(b) {
                crate::picture_purpose::Purpose::Functional => " (a functional picture: say what it does)",
                crate::picture_purpose::Purpose::TextImage => " (a picture of text: give the words)",
                crate::picture_purpose::Purpose::Complex => " (a complex picture: it needs a long description too)",
                _ => "",
            };
            self.add("missing-alt", format!("Picture {n} has no alternative text{kind}."), locate.clone());
            return;
        }
        if generic_alt(alt) {
            self.add("alt-generic", format!("Picture {n}'s alternative text, {}, is not a description.", quoted(alt)), locate.clone());
        } else if alt.chars().count() > 250 {
            self.add("alt-too-long", format!("Picture {n}'s alternative text is {} characters long.", alt.chars().count()), locate.clone());
        }
    }

    fn link(&mut self, addr: &str, text: &str, locate: &Locate) {
        let t = text.trim();
        let a = addr.trim();
        if t.is_empty() {
            self.add("link-empty", "A link has no text.".to_string(), locate.clone());
            return;
        }
        if a.is_empty() || a == "#" {
            self.add("link-empty", format!("The link {} has no address.", quoted(t)), locate.clone());
            return;
        }
        if let Some(name) = a.strip_prefix('#') {
            let exists = self.doc.pages.iter().flat_map(|p| &p.blocks).any(|b| block_has_bookmark(b, name));
            if !exists {
                self.add("link-broken", format!("The link {} points to the bookmark \"{name}\", which does not exist.", quoted(t)), locate.clone());
            }
        }
        let lower = t.to_lowercase();
        let words = lower.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
        let generic = ["here", "click here", "click", "link", "this link", "this", "more", "read more", "learn more", "more info", "page", "this page", "go", "info", "website", "this website", "download"];
        if generic.contains(&words.as_str()) {
            self.add("link-generic", format!("The link text {} does not say where the link goes.", quoted(t)), locate.clone());
        } else if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("www.") || lower.starts_with("mailto:") {
            self.add("link-url", format!("The link text is the address {}.", quoted(t)), locate.clone());
        }
    }

    fn table(&mut self, b: &Block, locate: &Locate, nested: bool) {
        let Some(rows) = &b.table_rows else { return };
        if nested {
            self.add("table-nested", "A table is inside another table.".to_string(), locate.clone());
        }
        let cell_text = |cell: &Vec<Block>| cell.iter().map(text_of).collect::<String>();
        let cell_has_content = |cell: &Vec<Block>| cell.iter().any(|b| !text_of(b).trim().is_empty() || matches!(b.block_kind, BlockType::Image | BlockType::Table));
        // Cells' own text: images, links, contrast and the rest.
        for cell in rows.iter().flatten() {
            for cb in cell {
                let text = text_of(cb);
                let loc = match cb.block_kind {
                    BlockType::Image => Locate::Image(self.images),
                    BlockType::Table => locate.clone(),
                    _ => snippet_of(&text).map(|s| Locate::Text { snippet: s, nth: 0 }).unwrap_or_else(|| locate.clone()),
                };
                if cb.block_kind == BlockType::Table {
                    self.table(cb, &loc, true);
                } else {
                    self.block_common(cb, &text, &loc);
                }
                if cb.block_kind == BlockType::Image {
                    self.images += 1;
                }
            }
        }
        let n = self.tables + 1;
        let is_layout = rows.len() <= 1 && rows.first().is_some_and(|r| r.len() <= 1);
        if b.table_header_rows == 0 && !is_layout {
            self.add("table-no-header", format!("Table {n} has no header row."), locate.clone());
        }
        let header = (b.table_header_rows.max(0) as usize).min(rows.len());
        for row in &rows[..header] {
            if row.iter().any(|c| !cell_has_content(c)) {
                self.add("table-empty-header", format!("Table {n}'s header row has an empty cell."), locate.clone());
                break;
            }
        }
        let width = rows.first().map_or(0, |r| r.len());
        if rows.iter().any(|r| r.len() != width) {
            self.add("table-irregular", format!("Table {n}'s rows do not all have {width} cells."), locate.clone());
        }
        // A whole row or column with nothing in it.
        let blank_row = rows.iter().any(|r| !r.is_empty() && r.iter().all(|c| !cell_has_content(c)));
        let blank_col = rows.len() > 1 && (0..width).any(|c| rows.iter().all(|r| r.get(c).is_none_or(|cell| !cell_has_content(cell))));
        if blank_row || blank_col {
            let _ = cell_text;
            self.add("table-blank-line", format!("Table {n} has a blank {}.", if blank_row { "row" } else { "column" }), locate.clone());
        }
    }

    fn notes(&mut self) {
        let doc = self.doc;
        for (pi, page) in doc.pages.iter().enumerate() {
            let _ = pi;
            for b in &page.blocks {
                for r in &b.runs {
                    if let Some(id) = &r.note_ref {
                        if !doc.notes.iter().any(|n| &n.id == id) {
                            let loc = snippet_of(&text_of(b)).map(|s| Locate::Text { snippet: s, nth: 0 }).unwrap_or(Locate::Document);
                            self.add("note-missing", format!("The footnote marker \"{}\" has no footnote.", r.text.trim()), loc);
                        }
                    }
                }
            }
        }
        for n in &doc.notes {
            if n.text().trim().is_empty() {
                self.add("note-empty", format!("The {} {} is empty.", n.kind, n.id), Locate::Document);
            }
        }
    }
}

fn block_has_bookmark(b: &Block, name: &str) -> bool {
    b.runs.iter().any(|r| r.bookmark.as_deref() == Some(name))
        || b.table_rows.iter().flatten().flatten().flatten().any(|cb| block_has_bookmark(cb, name))
}

/// "IMG_0042.jpg", "image", "picture", "photo 3", "Untitled", "graphic"...
fn generic_alt(alt: &str) -> bool {
    let lower = alt.trim().to_lowercase();
    let has_ext = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".tif", ".tiff", ".svg", ".webp"].iter().any(|e| lower.ends_with(e));
    if has_ext {
        return true;
    }
    let stripped: String = lower.chars().filter(|c| !c.is_ascii_digit() && !matches!(c, ' ' | '_' | '-' | '.' | ':' | '#')).collect();
    ["image", "img", "picture", "pic", "photo", "graphic", "figure", "fig", "untitled", "scan", "screenshot", "imageof", "pictureof", "photoof", "imagedescription", "alttext", "alt", "diagram", "chart"].contains(&stripped.as_str())
}

fn valid_language_tag(tag: &str) -> bool {
    let mut parts = tag.split(['-', '_']);
    let Some(primary) = parts.next() else { return false };
    if !(2..=3).contains(&primary.len()) || !primary.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Several spaces in a row inside the text, or an indent made of spaces.
fn has_layout_spaces(text: &str) -> bool {
    text.starts_with("   ") || text.trim_end().contains("   ")
}

/// The bullet or number typed at the start of a paragraph that is not in a list.
fn hand_typed_marker(plain: &str) -> Option<String> {
    for m in ["\u{2022}", "\u{00B7}", "\u{25E6}", "\u{25AA}", "\u{2023}", "-", "*", "\u{2013}", "\u{2014}"] {
        if let Some(rest) = plain.strip_prefix(m) {
            if rest.starts_with(' ') || rest.starts_with('\t') {
                return Some(m.to_string());
            }
        }
    }
    let chars: Vec<char> = plain.chars().take(6).collect();
    // 1. or 12) or (a) or a)
    let digits = chars.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=2).contains(&digits) && matches!(chars.get(digits), Some('.' | ')')) && matches!(chars.get(digits + 1), Some(' ' | '\t')) {
        return Some(chars[..=digits].iter().collect());
    }
    if chars.len() >= 4 && chars[0] == '(' && chars[1].is_alphanumeric() && chars[2] == ')' && chars[3] == ' ' {
        return Some(chars[..3].iter().collect());
    }
    if chars.len() >= 3 && chars[0].is_ascii_alphabetic() && chars[1] == ')' && chars[2] == ' ' {
        return Some(chars[..2].iter().collect());
    }
    None
}

fn parse_colour(s: &str) -> Option<(f64, f64, f64)> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f64::from);
    Some((v(0)?, v(2)?, v(4)?))
}

fn luminance((r, g, b): (f64, f64, f64)) -> f64 {
    let f = |c: f64| {
        let c = c / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}

/// The contrast ratio of a run's colour against its highlight (or white
/// paper), and the ratio WCAG asks for at its size; None if it has no colour.
fn contrast_of(r: &Run) -> Option<(f64, f64)> {
    let fg = parse_colour(r.colour.as_deref()?)?;
    let bg = r.highlight.as_deref().and_then(parse_colour).unwrap_or((255.0, 255.0, 255.0));
    let (a, b) = (luminance(fg), luminance(bg));
    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
    // 14 point bold or 18 point is large text (half-points).
    let large = r.font_size.is_some_and(|s| s >= 36 || (s >= 28 && r.bold));
    Some((ratio, if large { 3.0 } else { 4.5 }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Page;

    fn para(text: &str) -> Block {
        Block { runs: vec![Run { text: text.into(), ..Default::default() }], ..Default::default() }
    }
    fn heading(level: i32, text: &str) -> Block {
        Block { block_kind: BlockType::Heading, level, style: format!("Heading {level}"), runs: vec![Run { text: text.into(), ..Default::default() }], ..Default::default() }
    }
    fn image(alt: Option<&str>) -> Block {
        Block { block_kind: BlockType::Image, image_alt: alt.map(String::from), ..Default::default() }
    }
    fn cell(text: &str) -> Vec<Block> {
        vec![para(text)]
    }
    fn doc_of(blocks: Vec<Block>) -> Document {
        let mut d = Document::default();
        d.metadata.title = "A Book".into();
        d.metadata.author = "Someone".into();
        d.metadata.lang = "en".into();
        d.pages = vec![Page { blocks, ..Default::default() }];
        d
    }
    fn ids(doc: &Document, target: Target) -> Vec<&'static str> {
        check(doc, target).iter().map(|i| i.rule.id).collect()
    }

    #[test]
    fn a_clean_document_has_no_problems() {
        let d = doc_of(vec![heading(1, "Chapter"), para("Some text."), image(Some("A dog on a beach")), heading(2, "Part")]);
        for t in Target::ALL {
            assert!(ids(&d, t).iter().all(|id| id.starts_with("nimas-")), "{t:?}: {:?}", ids(&d, t));
        }
    }

    #[test]
    fn rule_ids_are_unique_and_every_rule_has_a_target_and_a_fix() {
        let mut seen = std::collections::HashSet::new();
        for r in RULES {
            assert!(seen.insert(r.id), "duplicate {}", r.id);
            assert!(!r.targets.is_empty() && !r.fix.is_empty() && !r.standards.is_empty(), "{}", r.id);
        }
    }

    #[test]
    fn pictures_need_a_description_that_is_one() {
        let d = doc_of(vec![heading(1, "H"), image(None), image(Some("   ")), image(Some("IMG_0042.jpg")), image(Some("image")), image(Some(&"x ".repeat(200)))]);
        let got = check(&d, Target::Epub);
        assert_eq!(got.iter().filter(|i| i.rule.id == "missing-alt").count(), 2);
        assert_eq!(got.iter().filter(|i| i.rule.id == "alt-generic").count(), 2);
        assert_eq!(got.iter().filter(|i| i.rule.id == "alt-too-long").count(), 1);
        assert_eq!(got[0].severity, Severity::Error, "errors come first");
        // The picture's place: the third one.
        let generic = got.iter().find(|i| i.rule.id == "alt-generic").unwrap();
        assert_eq!(generic.locate, Locate::Image(2));
    }

    #[test]
    fn metadata_is_an_error_for_pdf_epub_and_daisy_and_a_warning_for_word() {
        let mut d = doc_of(vec![heading(1, "H"), para("text")]);
        d.metadata.title.clear();
        d.metadata.lang.clear();
        for (t, sev) in [(Target::Pdf, Severity::Error), (Target::Epub, Severity::Error), (Target::Daisy, Severity::Error), (Target::Word, Severity::Warning), (Target::Web, Severity::Warning)] {
            let got = check(&d, t);
            assert_eq!(got.iter().find(|i| i.rule.id == "missing-title").unwrap().severity, sev, "{t:?}");
            assert_eq!(got.iter().find(|i| i.rule.id == "missing-language").unwrap().severity, sev, "{t:?}");
        }
        assert!(!ids(&d, Target::Audio).contains(&"missing-title"), "a recording needs no title");
        d.metadata.title = "Document1".into();
        d.metadata.lang = "english!".into();
        let got = ids(&d, Target::Pdf);
        assert!(got.contains(&"generic-title") && got.contains(&"invalid-language"));
        d.metadata.title = "report.docx".into();
        assert!(ids(&d, Target::Pdf).contains(&"generic-title"));
    }

    #[test]
    fn headings_are_checked_for_start_skips_and_empties() {
        let d = doc_of(vec![heading(2, "Start"), heading(4, "Jump"), heading(2, ""), para("x")]);
        let got = ids(&d, Target::Daisy);
        assert!(got.contains(&"heading-start") && got.contains(&"heading-skip") && got.contains(&"heading-empty"), "{got:?}");
        assert_eq!(check(&d, Target::Daisy)[0].rule.id, "heading-empty", "the error first");
    }

    #[test]
    fn a_long_document_needs_headings_but_a_short_one_does_not() {
        let short = doc_of((0..5).map(|i| para(&format!("Paragraph {i}"))).collect());
        assert!(!ids(&short, Target::Epub).contains(&"no-headings"));
        let long = doc_of((0..30).map(|i| para(&format!("Paragraph {i}"))).collect());
        assert!(ids(&long, Target::Epub).contains(&"no-headings"));
        assert!(ids(&long, Target::Audio).contains(&"no-headings"));
    }

    #[test]
    fn bold_short_lines_are_fake_headings_and_hand_typed_lists_are_found() {
        let mut bold = para("Chapter One");
        bold.runs[0].bold = true;
        let d = doc_of(vec![bold, para("- first"), para("1. second"), para("(a) third"), para("Plain.")]);
        let got = ids(&d, Target::Word);
        assert!(got.contains(&"fake-heading"), "{got:?}");
        assert_eq!(got.iter().filter(|r| **r == "fake-list").count(), 3);
        // A real list is not flagged, nor a bold sentence ending in a full stop.
        let mut item = para("- real");
        item.block_kind = BlockType::List;
        let mut sentence = para("This is bold.");
        sentence.runs[0].bold = true;
        let d = doc_of(vec![sentence, item, para("x")]);
        let got = ids(&d, Target::Word);
        assert!(!got.contains(&"fake-heading") && !got.contains(&"fake-list"), "{got:?}");
    }

    #[test]
    fn tables_need_a_header_row_and_a_regular_grid() {
        let table = |header: i32, rows: Vec<Vec<Vec<Block>>>| Block { block_kind: BlockType::Table, table_header_rows: header, table_rows: Some(rows), ..Default::default() };
        let good = doc_of(vec![table(1, vec![vec![cell("A"), cell("B")], vec![cell("1"), cell("2")]])]);
        assert!(ids(&good, Target::Word).is_empty(), "{:?}", ids(&good, Target::Word));
        let bad = doc_of(vec![table(0, vec![vec![cell("A"), cell("B")], vec![cell("1")]])]);
        let got = ids(&bad, Target::Pdf);
        assert!(got.contains(&"table-no-header") && got.contains(&"table-irregular"), "{got:?}");
        let blank = doc_of(vec![table(1, vec![vec![cell("A"), cell("")], vec![cell("1"), cell("")]])]);
        let got = ids(&blank, Target::Word);
        assert!(got.contains(&"table-empty-header") && got.contains(&"table-blank-line"), "{got:?}");
        assert!(!ids(&bad, Target::Audio).contains(&"table-no-header"));
        // A table inside a table, and a picture in a cell with no description.
        let inner = table(1, vec![vec![cell("x")]]);
        let outer = table(1, vec![vec![vec![inner], vec![image(None)]]]);
        let got = ids(&doc_of(vec![outer]), Target::Epub);
        assert!(got.contains(&"table-nested") && got.contains(&"missing-alt"), "{got:?}");
    }

    #[test]
    fn links_must_say_where_they_go_and_go_somewhere() {
        let link = |text: &str, addr: &str| Block { runs: vec![Run { text: text.into(), link: Some(addr.into()), ..Default::default() }], ..Default::default() };
        let mut marked = para("Target");
        marked.runs[0].bookmark = Some("here1".into());
        let d = doc_of(vec![
            link("click here", "https://a.example"),
            link("https://a.example/page", "https://a.example/page"),
            link("  ", "https://a.example"),
            link("see it", ""),
            link("Back", "#nowhere"),
            link("To target", "#here1"),
            link("The ScanMaster guide", "https://scanmaster.example"),
            marked,
        ]);
        let got = ids(&d, Target::Word);
        for want in ["link-generic", "link-url", "link-empty", "link-broken"] {
            assert!(got.contains(&want), "{want} in {got:?}");
        }
        assert_eq!(got.iter().filter(|r| **r == "link-empty").count(), 2);
        assert_eq!(got.iter().filter(|r| **r == "link-broken").count(), 1, "the bookmark that exists is fine");
    }

    #[test]
    fn contrast_follows_wcag() {
        let coloured = |c: &str, h: Option<&str>| Block { runs: vec![Run { text: "Words here".into(), colour: Some(c.into()), highlight: h.map(String::from), ..Default::default() }], ..Default::default() };
        let d = doc_of(vec![coloured("#000000", None), coloured("#FFFFFF", None), coloured("#777777", None), coloured("#FFFF00", Some("#FFFFFF"))]);
        let got = check(&d, Target::Word);
        assert_eq!(got.iter().filter(|i| i.rule.id == "contrast").count(), 3, "{:?}", got.iter().map(|i| &i.message).collect::<Vec<_>>());
        // #767676 is the lightest grey that passes on white (4.54:1).
        assert!(!ids(&doc_of(vec![coloured("#767676", None)]), Target::Word).contains(&"contrast"));
    }

    #[test]
    fn small_text_layout_spaces_blank_paragraphs_and_capitals_are_tips() {
        let mut small = para("Small print");
        small.runs[0].font_size = Some(14);
        let d = doc_of(vec![
            small,
            para("a    b"),
            para("one"),
            para(""),
            para(""),
            para("two"),
            para("THIS IS A LONG SENTENCE WRITTEN ENTIRELY IN CAPITAL LETTERS"),
            para("A SHORT ONE"),
        ]);
        let got = check(&d, Target::Pdf);
        for want in ["small-text", "layout-spaces", "empty-paragraphs", "all-caps"] {
            let i = got.iter().find(|i| i.rule.id == want).unwrap_or_else(|| panic!("{want}"));
            assert_eq!(i.severity, Severity::Tip);
        }
        assert_eq!(got.iter().filter(|i| i.rule.id == "all-caps").count(), 1, "a short one is fine");
        // The blank paragraphs are placed after the one before them.
        let blank = got.iter().find(|i| i.rule.id == "empty-paragraphs").unwrap();
        assert_eq!(blank.locate, Locate::Text { snippet: "one".into(), nth: 0 });
    }

    #[test]
    fn notes_comments_and_scanned_pages_are_found() {
        let mut p = para("Text");
        p.runs.push(Run { text: "7".into(), note_ref: Some("n7".into()), ..Default::default() });
        let mut d = doc_of(vec![p]);
        d.notes.push(crate::Note { id: "n1".into(), kind: "footnote".into(), runs: vec![] });
        d.comments.push(crate::DocComment { id: "c1".into(), ..Default::default() });
        d.pages.push(Page { image_path: Some("scan.png".into()), ..Default::default() });
        let got = ids(&d, Target::Epub);
        for want in ["note-missing", "note-empty", "unresolved-comments", "page-image-only"] {
            assert!(got.contains(&want), "{want} in {got:?}");
        }
        assert!(!ids(&d, Target::Pdf).contains(&"unresolved-comments"), "a PDF keeps no comments");
        assert_eq!(check(&d, Target::Epub).iter().find(|i| i.rule.id == "page-image-only").unwrap().message, "Page 2 is only a picture; it has no text to read.");
    }

    #[test]
    fn an_empty_document_is_an_error_and_many_of_one_kind_are_summed_up() {
        let d = doc_of(vec![]);
        assert_eq!(ids(&d, Target::Word), vec!["no-content"]);
        let d = doc_of((0..40).map(|_| image(None)).chain([heading(1, "H")]).collect());
        let got = check(&d, Target::Word);
        assert_eq!(got.iter().filter(|i| i.rule.id == "missing-alt").count(), 26, "25 and a summary");
        assert!(got.iter().any(|i| i.message.starts_with("...and 15 more")));
        assert_eq!(summary(&got), "26 errors");
    }

    #[test]
    fn same_opening_paragraphs_are_told_apart_and_files_map_to_targets() {
        let d = doc_of(vec![heading(1, "H"), para("Same start"), heading(3, "Same start")]);
        let skip = check(&d, Target::Word).into_iter().find(|i| i.rule.id == "heading-skip").unwrap();
        assert_eq!(skip.locate, Locate::Text { snippet: "Same start".into(), nth: 1 });
        for (name, t) in [("a.docx", Target::Word), ("a.PDF", Target::Pdf), ("b.epub", Target::Epub), ("book.opf", Target::Daisy), ("D:\\x\\ncc.html", Target::Daisy), ("p.html", Target::Web)] {
            assert_eq!(Target::for_file_name(name), Some(t), "{name}");
        }
        assert_eq!(Target::for_file_name("a.txt"), None);
        assert_eq!(Target::for_file_name("noextension"), None);
    }

    #[test]
    fn nimas_rules_say_what_is_missing_only_for_a_nimas_book() {
        let d = doc_of(vec![para("x")]);
        assert!(ids(&d, Target::Nimas).contains(&"nimas-missing"));
        assert!(!ids(&d, Target::Daisy).contains(&"nimas-missing"));
    }

}
