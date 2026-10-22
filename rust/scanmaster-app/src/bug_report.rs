//! Help > Report a Bug: a report written in the form becomes an issue on GitHub, where it can be tracked. This is
//! the part without windows: what the report says, the system information added to it, and the two ways it is
//! sent - made as an issue directly with the user's own GitHub access token, or put into the address of GitHub's
//! "new issue" page for the browser to finish (no sign-in stored anywhere). The window is `dialogs::bug_report`.

/// The public repository issues are opened in (the source repository is private).
pub(crate) const REPO: &str = "DeenadayalanMoodley/ScanMaster-releases";

/// What GitHub accepts in the address of a page, comfortably (it refuses about 8 KB).
const MAX_URL_BYTES: usize = 6500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Bug,
    Feature,
    Question,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Bug, Kind::Feature, Kind::Question];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Bug => "Bug report",
            Kind::Feature => "Feature request",
            Kind::Question => "Question",
        }
    }

    /// The label the issue is given on GitHub (all three exist in the repository).
    pub fn github_label(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Feature => "enhancement",
            Kind::Question => "question",
        }
    }

    fn title_prefix(self) -> &'static str {
        match self {
            Kind::Bug => "",
            Kind::Feature => "[Feature] ",
            Kind::Question => "[Question] ",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Report {
    pub kind: Kind,
    pub title: String,
    pub what: String,
    pub steps: String,
    pub expected: String,
    /// The system information to add, empty if the user left it out.
    pub system: String,
    /// The end of the log to add, empty if the user left it out.
    pub log: String,
}

impl Report {
    pub fn issue_title(&self) -> String {
        let t = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("{}{}", self.kind.title_prefix(), t)
    }

    /// The text of the issue, in Markdown.
    pub fn body(&self) -> String {
        let mut out = String::new();
        let mut section = |heading: &str, text: &str| {
            let text = text.trim();
            if !text.is_empty() {
                out.push_str(&format!("### {heading}\n\n{text}\n\n"));
            }
        };
        match self.kind {
            Kind::Bug => {
                section("What happened", &self.what);
                section("Steps to reproduce", &self.steps);
                section("What I expected", &self.expected);
            }
            Kind::Feature => {
                section("What I would like", &self.what);
                section("Why it would help", &self.steps);
                section("Anything else", &self.expected);
            }
            Kind::Question => {
                section("My question", &self.what);
                section("What I have tried", &self.steps);
                section("Anything else", &self.expected);
            }
        }
        if !self.system.trim().is_empty() {
            out.push_str(&format!("### System information\n\n{}\n\n", self.system.trim()));
        }
        if !self.log.trim().is_empty() {
            out.push_str(&format!("<details><summary>End of the log</summary>\n\n```\n{}\n```\n\n</details>\n", self.log.trim()));
        }
        out.trim_end().to_string() + "\n"
    }

    /// The body with the log left out first, then cut, until `url` for it fits: (body, whether anything was lost).
    fn body_fitting(&self, limit: usize) -> (String, bool) {
        let fits = |b: &str| url_for(self, b).len() <= limit;
        let full = self.body();
        if fits(&full) {
            return (full, false);
        }
        let mut without_log = self.clone();
        without_log.log.clear();
        let body = without_log.body();
        if fits(&body) {
            return (body, true);
        }
        // Cut the text itself, by characters, until it fits.
        let note = "\n\n*(Cut to fit the address: the whole report was copied to the clipboard.)*";
        let mut chars: Vec<char> = body.chars().collect();
        while !chars.is_empty() {
            let cut = (chars.len() / 10).max(1);
            chars.truncate(chars.len() - cut);
            let candidate: String = chars.iter().collect::<String>() + note;
            if fits(&candidate) {
                return (candidate, true);
            }
        }
        (note.trim().to_string(), true)
    }
}

/// Percent-encoding for a query value (spaces as %20).
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn url_for(report: &Report, body: &str) -> String {
    format!(
        "https://github.com/{REPO}/issues/new?labels={}&title={}&body={}",
        encode(report.kind.github_label()),
        encode(&report.issue_title()),
        encode(body)
    )
}

/// The address of GitHub's new-issue page with the report filled in, and whether part of it had to be left out to
/// fit (the clipboard then has all of it).
pub(crate) fn browser_url(report: &Report) -> (String, bool) {
    let (body, cut) = report.body_fitting(MAX_URL_BYTES);
    (url_for(report, &body), cut)
}

pub(crate) fn api_payload(report: &Report) -> serde_json::Value {
    serde_json::json!({
        "title": report.issue_title(),
        "body": report.body(),
        "labels": [report.kind.github_label()],
    })
}

/// What a GitHub answer to making an issue means, in words for the user.
pub(crate) fn explain_status(status: u16, message: &str) -> String {
    let detail = if message.is_empty() { String::new() } else { format!(" ({message})") };
    match status {
        401 => format!("GitHub did not accept the access token{detail}. Check that it is copied whole and has not expired."),
        403 => format!("GitHub refused{detail}. The token needs permission to write Issues on {REPO}, or too many requests were made; try again later."),
        404 => format!("GitHub could not find {REPO} for this token{detail}. The token needs access to that repository with the Issues permission."),
        410 => format!("Issues are turned off for {REPO}{detail}."),
        422 => format!("GitHub did not accept the report{detail}."),
        s if s >= 500 => format!("GitHub had a problem (HTTP {s}){detail}. Try again in a few minutes."),
        s => format!("GitHub answered HTTP {s}{detail}."),
    }
}

/// Makes the issue with the user's access token; the address of the new issue.
pub(crate) fn create_issue(token: &str, report: &Report) -> Result<String, String> {
    use std::io::Read;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(40)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .post(&format!("https://api.github.com/repos/{REPO}/issues"))
        .header("Authorization", &format!("Bearer {}", token.trim()))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "ScanMaster-Rust (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)")
        .header("Content-Type", "application/json")
        .send(api_payload(report).to_string())
        .map_err(|e| format!("Could not reach GitHub: {e}"))?;
    let status = response.status().as_u16();
    let mut body = String::new();
    let _ = response.body_mut().as_reader().take(1024 * 1024).read_to_string(&mut body);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if status == 201 {
        return json.get("html_url").and_then(|u| u.as_str()).map(str::to_string).ok_or_else(|| "GitHub made the issue but did not say where.".to_string());
    }
    let message = json.get("message").and_then(|m| m.as_str()).unwrap_or("");
    Err(explain_status(status, message))
}

/// Takes the user's name out of paths in `text` (the log has paths), so it is not published by accident.
pub(crate) fn redact(text: &str) -> String {
    let mut out = text.to_string();
    let mut names: Vec<String> = Vec::new();
    for var in ["USERPROFILE"] {
        if let Ok(v) = std::env::var(var) {
            if v.len() > 3 {
                names.push(v);
            }
        }
    }
    for name in names {
        for form in [name.clone(), name.replace('\\', "/"), name.replace('\\', "\\\\")] {
            out = replace_ignore_case(&out, &form, "%USERPROFILE%");
        }
    }
    if let Ok(user) = std::env::var("USERNAME") {
        if user.len() > 2 {
            out = replace_ignore_case(&out, &user, "<user>");
        }
    }
    out
}

fn replace_ignore_case(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return text.to_string();
    }
    let (lt, lf) = (text.to_lowercase(), from.to_lowercase());
    // Lower-casing can change a string's length (rare); then leave the text alone rather than cut it wrongly.
    if lt.len() != text.len() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut at = 0;
    while let Some(i) = lt[at..].find(&lf) {
        out.push_str(&text[at..at + i]);
        out.push_str(to);
        at += i + from.len();
    }
    out.push_str(&text[at..]);
    out
}

/// The last `lines` lines of the log text, with the user's name taken out.
pub(crate) fn log_tail(log: &str, lines: usize) -> String {
    let all: Vec<&str> = log.lines().collect();
    let start = all.len().saturating_sub(lines);
    redact(&all[start..].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(kind: Kind) -> Report {
        Report {
            kind,
            title: "  The  list \n is empty ".into(),
            what: "I pressed Search and nothing came.".into(),
            steps: "1. Open the Library\n2. Search for tom".into(),
            expected: "Some books.".into(),
            system: "- ScanMaster 2.26.1\n- Windows 11".into(),
            log: "2026-10-22 INF [Library] hello".into(),
        }
    }

    #[test]
    fn a_bug_report_becomes_sections_in_markdown() {
        let r = report(Kind::Bug);
        assert_eq!(r.issue_title(), "The list is empty");
        let b = r.body();
        assert!(b.starts_with("### What happened\n\nI pressed Search and nothing came.\n\n### Steps to reproduce\n\n1. Open the Library"), "{b}");
        assert!(b.contains("### What I expected\n\nSome books.") && b.contains("### System information\n\n- ScanMaster 2.26.1"));
        assert!(b.contains("<details><summary>End of the log</summary>") && b.contains("```\n2026-10-22 INF [Library] hello\n```"));
        assert!(b.ends_with("</details>\n"));
    }

    #[test]
    fn a_feature_request_and_a_question_have_their_own_headings_and_titles() {
        assert_eq!(report(Kind::Feature).issue_title(), "[Feature] The list is empty");
        assert!(report(Kind::Feature).body().starts_with("### What I would like"));
        assert!(report(Kind::Question).body().starts_with("### My question"));
        assert_eq!(Kind::Feature.github_label(), "enhancement");
        assert_eq!(Kind::Question.github_label(), "question");
    }

    #[test]
    fn empty_sections_and_left_out_details_are_not_written() {
        let r = Report { steps: String::new(), expected: "  ".into(), system: String::new(), log: String::new(), ..report(Kind::Bug) };
        let b = r.body();
        assert_eq!(b, "### What happened\n\nI pressed Search and nothing came.\n");
    }

    #[test]
    fn the_browser_address_carries_label_title_and_body() {
        let (url, cut) = browser_url(&report(Kind::Bug));
        assert!(!cut);
        assert!(url.starts_with("https://github.com/DeenadayalanMoodley/ScanMaster-releases/issues/new?labels=bug&title=The%20list%20is%20empty&body=%23%23%23%20What%20happened"), "{url}");
        assert!(url.len() < MAX_URL_BYTES);
    }

    #[test]
    fn a_long_report_is_cut_to_fit_the_address_log_first() {
        let mut r = report(Kind::Bug);
        r.log = "x line of the log\n".repeat(2000);
        let (url, cut) = browser_url(&r);
        assert!(cut && url.len() <= MAX_URL_BYTES, "{}", url.len());
        assert!(!url.contains("End%20of%20the%20log"), "the log goes first");
        assert!(url.contains("What%20happened"));
        r.what = "word ".repeat(5000);
        let (url, cut) = browser_url(&r);
        assert!(cut && url.len() <= MAX_URL_BYTES);
        assert!(url.contains("Cut%20to%20fit"));
    }

    #[test]
    fn the_api_payload_has_title_body_and_label() {
        let p = api_payload(&report(Kind::Feature));
        assert_eq!(p["title"], "[Feature] The list is empty");
        assert_eq!(p["labels"][0], "enhancement");
        assert!(p["body"].as_str().unwrap().contains("What I would like"));
    }

    #[test]
    fn github_answers_are_explained() {
        assert!(explain_status(401, "Bad credentials").contains("did not accept the access token"));
        assert!(explain_status(404, "").contains("DeenadayalanMoodley/ScanMaster-releases"));
        assert!(explain_status(403, "x").contains("permission"));
        assert!(explain_status(502, "").contains("try again") || explain_status(502, "").contains("Try again"));
        assert!(explain_status(418, "teapot").contains("418") && explain_status(418, "teapot").contains("teapot"));
    }

    #[test]
    fn the_users_name_is_taken_out_of_the_log() {
        std::env::set_var("USERPROFILE", r"C:\Users\Jane Doe");
        std::env::set_var("USERNAME", "Jane Doe");
        let log = "opened C:\\Users\\Jane Doe\\Documents\\a.docx and c:\\users\\jane doe\\x, user Jane Doe";
        let out = redact(log);
        assert!(!out.to_lowercase().contains("jane doe"), "{out}");
        assert!(out.contains("%USERPROFILE%\\Documents\\a.docx"));
        let tail = log_tail("a\nb\nc\nd", 2);
        assert_eq!(tail, "c\nd");
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    /// Talks to GitHub with a token that cannot be valid: nothing is created, but the request, the answer and the
    /// explanation of it are all exercised.
    #[test]
    #[ignore = "uses the network"]
    fn a_bad_token_is_explained() {
        let r = Report { kind: Kind::Bug, title: "t".into(), what: "w".into(), steps: String::new(), expected: String::new(), system: String::new(), log: String::new() };
        let err = create_issue("ghp_this_is_not_a_real_token_0000000000000000", &r).unwrap_err();
        assert!(err.contains("did not accept the access token"), "{err}");
    }
}
