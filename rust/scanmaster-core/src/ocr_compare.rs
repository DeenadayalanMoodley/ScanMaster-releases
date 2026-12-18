//! Comparing what several OCR engines read from the same page: the lines
//! where they disagree, written so each can be read out ("line 4: Tesseract
//! says X, PaddleOCR says Y"), and the request that asks an AI model to help
//! judge them. Pure functions: the app runs the engines.

/// What one engine read.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineRun {
    pub name: String,
    pub seconds: f32,
    /// Average confidence `0.0..=1.0`, for engines that report one.
    pub confidence: Option<f32>,
    pub text: String,
    /// Why the engine gave nothing.
    pub error: Option<String>,
}

impl EngineRun {
    /// "Tesseract: 1.2 seconds, confidence 91%, 214 words" - what the results list says.
    pub fn describe(&self) -> String {
        if let Some(e) = &self.error {
            return format!("{}: failed after {:.1} seconds: {e}", self.name, self.seconds);
        }
        let words = self.text.split_whitespace().count();
        let conf = self.confidence.map(|c| format!("confidence {}%", (c * 100.0).round() as i32)).unwrap_or_else(|| "no confidence reported".into());
        format!("{}: {:.1} seconds, {conf}, {words} word{}", self.name, self.seconds, if words == 1 { "" } else { "s" })
    }
}

/// The text's lines, trimmed and with runs of spaces made one; empty lines dropped.
pub fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Equal(usize, usize),
    Del(usize),
    Ins(usize),
}

/// A longest-common-subsequence diff of two line lists.
fn diff(a: &[String], b: &[String]) -> Vec<Op> {
    let (n, m) = (a.len(), b.len());
    if n.saturating_mul(m) > 4_000_000 {
        // Too big to align: pair by position.
        let mut ops = Vec::new();
        for i in 0..n.max(m) {
            match (i < n, i < m) {
                (true, true) if a[i] == b[i] => ops.push(Op::Equal(i, i)),
                (true, true) => {
                    ops.push(Op::Del(i));
                    ops.push(Op::Ins(i));
                }
                (true, false) => ops.push(Op::Del(i)),
                _ => ops.push(Op::Ins(i)),
            }
        }
        return ops;
    }
    let mut t = vec![0u32; (n + 1) * (m + 1)];
    let w = m + 1;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * w + j] = if a[i] == b[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut ops = Vec::new();
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push(Op::Equal(i, j));
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            ops.push(Op::Del(i));
            i += 1;
        } else {
            ops.push(Op::Ins(j));
            j += 1;
        }
    }
    while i < n {
        ops.push(Op::Del(i));
        i += 1;
    }
    while j < m {
        ops.push(Op::Ins(j));
        j += 1;
    }
    ops
}

/// How one other engine's lines differ from the reference's.
struct Aligned {
    /// For each reference line, what this engine has there: `None` when the
    /// same, `Some("")` when the engine has no such line.
    at: Vec<Option<String>>,
    /// Extra lines this engine has after each reference line (index 0 is
    /// before the first line, index i+1 after reference line i).
    extra: Vec<Vec<String>>,
}

fn align(reference: &[String], other: &[String]) -> Aligned {
    let ops = diff(reference, other);
    let mut at: Vec<Option<String>> = vec![None; reference.len()];
    let mut extra: Vec<Vec<String>> = vec![Vec::new(); reference.len() + 1];
    let mut k = 0;
    let mut last_ref_seen = 0usize; // number of reference lines passed so far
    while k < ops.len() {
        if let Op::Equal(i, _) = ops[k] {
            last_ref_seen = i + 1;
            k += 1;
            continue;
        }
        // A hunk: consecutive deletes and inserts.
        let mut dels = Vec::new();
        let mut ins = Vec::new();
        while k < ops.len() {
            match ops[k] {
                Op::Del(i) => dels.push(i),
                Op::Ins(j) => ins.push(j),
                Op::Equal(..) => break,
            }
            k += 1;
        }
        for t in 0..dels.len().max(ins.len()) {
            match (dels.get(t), ins.get(t)) {
                (Some(&d), Some(&j)) => at[d] = Some(other[j].clone()),
                (Some(&d), None) => at[d] = Some(String::new()),
                (None, Some(&j)) => {
                    let after = dels.last().map(|d| d + 1).unwrap_or(last_ref_seen);
                    extra[after].push(other[j].clone());
                }
                (None, None) => {}
            }
        }
        if let Some(d) = dels.last() {
            last_ref_seen = d + 1;
        }
    }
    Aligned { at, extra }
}

fn short(s: &str) -> String {
    if s.chars().count() > 160 {
        format!("{}…", s.chars().take(160).collect::<String>().trim_end())
    } else {
        s.to_string()
    }
}

/// The differences between the engines that read the page, one entry each,
/// in page order. The first engine that gave text is the reference: line
/// numbers are its own. Empty when they all read the same lines.
pub fn differences(runs: &[EngineRun]) -> Vec<String> {
    let ok: Vec<&EngineRun> = runs.iter().filter(|r| r.error.is_none()).collect();
    if ok.len() < 2 {
        return Vec::new();
    }
    let reference = lines_of(&ok[0].text);
    let others: Vec<(&EngineRun, Aligned)> = ok[1..].iter().map(|r| (*r, align(&reference, &lines_of(&r.text)))).collect();
    let mut out = Vec::new();
    let extras = |idx: usize, out: &mut Vec<String>| {
        for (run, al) in &others {
            for line in &al.extra[idx] {
                if idx == 0 {
                    out.push(format!("before line 1: {} has an extra line: {}", run.name, short(line)));
                } else {
                    out.push(format!("after line {idx}: {} has an extra line: {}", run.name, short(line)));
                }
            }
        }
    };
    extras(0, &mut out);
    for (i, line) in reference.iter().enumerate() {
        if others.iter().any(|(_, al)| al.at[i].is_some()) {
            let mut says = vec![format!("{} says {}", ok[0].name, short(line))];
            for (run, al) in &others {
                let text = match &al.at[i] {
                    Some(t) if t.is_empty() => "nothing here".to_string(),
                    Some(t) => short(t),
                    None => short(line),
                };
                says.push(format!("{} says {}", run.name, text));
            }
            out.push(format!("line {}: {}", i + 1, says.join(", ")));
        }
        extras(i + 1, &mut out);
    }
    out
}

/// The most the AI is sent, in characters.
pub const AI_LIMIT: usize = 12_000;

/// The request text for the AI: each engine's name, time, confidence and
/// text, and the differences. Never the page image. Cut to `AI_LIMIT`
/// characters; the flag says whether anything was left out.
pub fn ai_request(runs: &[EngineRun], differences: &[String]) -> (String, bool) {
    let ok: Vec<&EngineRun> = runs.iter().filter(|r| r.error.is_none()).collect();
    let mut truncated = false;
    let mut diffs = String::new();
    for d in differences {
        diffs.push_str(&format!("- {d}\n"));
    }
    let diff_budget = AI_LIMIT / 3;
    if diffs.chars().count() > diff_budget {
        diffs = diffs.chars().take(diff_budget).collect();
        diffs.push_str("\n[Differences cut here.]\n");
        truncated = true;
    }
    let head = format!("Text read from one page by {} OCR engines.\n\n", ok.len());
    let used = head.chars().count() + diffs.chars().count() + 40;
    let per_engine = AI_LIMIT.saturating_sub(used) / ok.len().max(1);
    let mut body = String::new();
    for r in &ok {
        let header = format!("=== {} ({:.1} seconds, {}) ===\n", r.name, r.seconds, r.confidence.map(|c| format!("confidence {}%", (c * 100.0).round() as i32)).unwrap_or_else(|| "no confidence reported".into()));
        let room = per_engine.saturating_sub(header.chars().count() + 1);
        let text: String = if r.text.chars().count() > room {
            truncated = true;
            let mut t: String = r.text.chars().take(room.saturating_sub(24)).collect();
            t.push_str("\n[Text cut here.]");
            t
        } else {
            r.text.clone()
        };
        body.push_str(&header);
        body.push_str(&text);
        body.push_str("\n\n");
    }
    let mut all = format!("{head}{body}=== Lines where the engines differ (numbers follow {}) ===\n{}", ok.first().map(|r| r.name.as_str()).unwrap_or(""), if diffs.is_empty() { "None.\n".to_string() } else { diffs });
    if all.chars().count() > AI_LIMIT {
        all = all.chars().take(AI_LIMIT).collect();
        truncated = true;
    }
    (all, truncated)
}

/// The instruction sent with the text.
pub const AI_SYSTEM: &str = "You help a blind reader judge OCR results. You are given the text several OCR engines read from the same page, with how long each took and how sure it was, and the lines where they differ. Say which engine's text is most likely correct overall and, for each difference, which reading is likely right and why (a word that does not exist, a misread letter, a missing line). Be brief and plain. You cannot see the page, so say when you cannot tell.";

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str, text: &str) -> EngineRun {
        EngineRun { name: name.into(), seconds: 1.25, confidence: Some(0.9), text: text.into(), error: None }
    }

    #[test]
    fn a_misread_word_reads_as_line_n_a_says_x_b_says_y() {
        let a = run("Tesseract", "Chapter One\nIt was a dark night\nThe end");
        let b = run("PaddleOCR", "Chapter One\nIt was a dork night\nThe end");
        assert_eq!(differences(&[a, b]), vec!["line 2: Tesseract says It was a dark night, PaddleOCR says It was a dork night".to_string()]);
    }

    #[test]
    fn identical_text_has_no_differences_and_a_failed_engine_is_ignored() {
        let a = run("A", "one\ntwo");
        let b = run("B", "one\n\ntwo  ");
        let mut c = run("C", "");
        c.error = Some("not installed".into());
        assert!(differences(&[a, b, c]).is_empty());
    }

    #[test]
    fn missing_and_extra_lines_are_told_from_misreads() {
        let a = run("A", "one\ntwo\nthree\nfour");
        let b = run("B", "one\nthree\nfour\nfive");
        let d = differences(&[a, b]);
        assert_eq!(d, vec!["line 2: A says two, B says nothing here".to_string(), "after line 4: B has an extra line: five".to_string()]);
    }

    #[test]
    fn three_engines_all_speak_on_a_differing_line() {
        let d = differences(&[run("A", "x1\nsame"), run("B", "x2\nsame"), run("C", "x1\nsame")]);
        assert_eq!(d, vec!["line 1: A says x1, B says x2, C says x1".to_string()]);
    }

    #[test]
    fn the_run_is_described_for_the_results_list() {
        assert_eq!(run("Tesseract", "a b c").describe(), "Tesseract: 1.2 seconds, confidence 90%, 3 words");
        let mut f = run("Mistral", "");
        f.error = Some("no key".into());
        assert!(f.describe().contains("failed"));
        let mut n = run("Windows OCR", "x");
        n.confidence = None;
        assert!(n.describe().contains("no confidence reported"));
    }

    #[test]
    fn the_ai_request_has_names_times_and_differences_and_is_cut_at_the_limit() {
        let a = run("Tesseract", "alpha\nbeta");
        let b = run("PaddleOCR", "alpha\nbet4");
        let d = differences(&[a.clone(), b.clone()]);
        let (text, cut) = ai_request(&[a, b], &d);
        assert!(!cut);
        assert!(text.contains("=== Tesseract (1.2 seconds, confidence 90%) ===") && text.contains("line 2: Tesseract says beta, PaddleOCR says bet4"));
        let big = "word ".repeat(10_000);
        let (text, cut) = ai_request(&[run("A", &big), run("B", &big)], &[]);
        assert!(cut && text.chars().count() <= AI_LIMIT, "{}", text.chars().count());
        assert!(text.contains("[Text cut here.]"));
    }
}
