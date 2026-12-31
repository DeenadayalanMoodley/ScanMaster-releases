//! Docling - local, offline layout analysis for PDF import (headings, lists,
//! tables, code, pictures with captions, reading order, running headers and
//! footers removed), for text PDFs and scans alike.
//!
//! Runs `docling-rs.exe` (docling-project/docling.rs, MIT) from the Plugin
//! Manager add-on in `tools/docling/`, as a separate process: it needs
//! `ort 2.0.0-rc.13` while this app pins `=2.0.0-rc.12` for PaddleOCR, and a
//! separate process also keeps its ~3 GB peak memory and any crash out of the
//! editor. Scans are OCR'd with the bundled Tesseract (all installed languages;
//! measured faster and more accurate than Docling's own English/Chinese-only
//! PP-OCR). Output is Docling's JSON, read by
//! `scanmaster_core::docling_json`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Where the Plugin Manager add-on installs (`addon_catalog::build_docling`).
pub const ADDON_ROOT: &str = "tools/docling";
const EXE_NAME: &str = "docling-rs.exe";

fn find_root() -> Option<PathBuf> {
    let home = crate::app_paths::AppPaths::resolve().ok()?.home_directory;
    let root = scanmaster_core::app_paths::addon_path(&home, ADDON_ROOT);
    root.join(EXE_NAME).is_file().then_some(root)
}

pub fn is_available() -> bool {
    find_root().is_some()
}

/// Converts a PDF with Docling. `language` is the import dialog's language
/// code (Tesseract language for scans, spelling dictionary for re-joining
/// letter-spaced words). `on_progress(done, total)` gets page counts as
/// Docling reports them (it prints a dot every 10 pages). Setting `cancel`
/// kills the process.
pub fn convert(
    pdf_bytes: &[u8],
    title: &str,
    language: &str,
    on_progress: &dyn Fn(u32, u32),
    cancel: Option<&AtomicBool>,
) -> Result<scanmaster_core::Document, String> {
    let root = find_root().ok_or("Docling is not installed. Install it from Tools > Plugin Manager.")?;
    let work = std::env::temp_dir().join(format!("scanmaster_docling_{}_{}", std::process::id(), unique_suffix()));
    std::fs::create_dir_all(&work).map_err(|e| format!("could not create a temp folder: {e}"))?;
    let result = run(&root, &work, "document.pdf", pdf_bytes, title, language, on_progress, cancel);
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Converts a picture (PNG, JPEG, ...) with Docling: text recognised with Tesseract, in layout
/// (headings, lists, tables), as a one-page document.
pub fn convert_picture(bytes: &[u8], extension: &str, title: &str, language: &str, cancel: Option<&AtomicBool>) -> Result<scanmaster_core::Document, String> {
    let root = find_root().ok_or("Docling is not installed. Install it from Tools > Plugin Manager.")?;
    let work = std::env::temp_dir().join(format!("scanmaster_docling_{}_{}", std::process::id(), unique_suffix()));
    std::fs::create_dir_all(&work).map_err(|e| format!("could not create a temp folder: {e}"))?;
    let ext: String = extension.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let result = run(&root, &work, &format!("picture.{ext}"), bytes, title, language, &|_, _| {}, cancel);
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// File types Docling opens directly (no layout models or OCR involved, so
/// they convert in well under a second): PowerPoint and Excel, which
/// ScanMaster has no importer of its own for.
pub const OFFICE_EXTENSIONS: &[&str] = &["pptx", "xlsx", "xls"];

/// Converts a PowerPoint or Excel file with Docling: each slide or sheet
/// becomes a page (sheets headed by their names).
pub fn convert_office_file(path: &Path, title: &str) -> Result<scanmaster_core::Document, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let root = find_root().ok_or_else(|| {
        format!(
            "Opening .{ext} files needs the Docling add-on. Install \"Docling document layout\" from Tools > Plugin Manager, then open the file again."
        )
    })?;
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
    let work = std::env::temp_dir().join(format!("scanmaster_docling_{}_{}", std::process::id(), unique_suffix()));
    std::fs::create_dir_all(&work).map_err(|e| format!("could not create a temp folder: {e}"))?;
    let result = run(&root, &work, &format!("document.{ext}"), &bytes, title, "en", &|_, _| {}, None);
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[allow(clippy::too_many_arguments)]
fn run(
    root: &Path,
    work: &Path,
    input_name: &str,
    input_bytes: &[u8],
    title: &str,
    language: &str,
    on_progress: &dyn Fn(u32, u32),
    cancel: Option<&AtomicBool>,
) -> Result<scanmaster_core::Document, String> {
    let input = work.join(input_name);
    std::fs::write(&input, input_bytes).map_err(|e| format!("could not write a temp copy of the file: {e}"))?;

    let mut cmd = Command::new(root.join(EXE_NAME));
    cmd.current_dir(root) // it finds .models\ and .pdfium\ next to the CWD
        .args(["--to", "json", "--images", "embedded", "--output"])
        .arg(work)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    match crate::ocr_tesseract::setup_for(language) {
        Some((exe, tessdata, lang)) => {
            cmd.args(["--ocr-engine", "tesseract", "--ocr-lang", &lang]).env("DOCLING_TESSERACT", exe);
            if let Some(dir) = tessdata {
                cmd.env("DOCLING_RS_TESSDATA_DIR", dir);
            }
        }
        None => {
            scanmaster_core::logging::log_warn("Docling", "Tesseract not found; scans use Docling's own English OCR");
        }
    }
    cmd.arg(&input);
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| format!("could not start Docling: {e}"))?;
    // Everything Docling starts ends with it when this is dropped (cancel, a stall, an error).
    let job = crate::proc_runner::KillOnCloseJob::new();
    if let Some(job) = &job {
        let _ = job.add(&child);
    }

    // stderr: "start: <file> (N pages)", then one '.' per 10 finished pages.
    let stderr = child.stderr.take();
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let reader = std::thread::spawn(move || {
        let Some(mut stderr) = stderr else { return };
        let mut buf = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    let mut log = String::new();
    let mut progress = StderrProgress::default();
    let started = std::time::Instant::now();
    let mut last_output = std::time::Instant::now();
    let status = loop {
        while let Ok(chunk) = rx.try_recv() {
            last_output = std::time::Instant::now();
            let text = String::from_utf8_lossy(&chunk);
            if let Some((done, total)) = progress.feed(&text) {
                on_progress(done, total);
            }
            log.push_str(&text);
        }
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            let _ = reader.join();
            return Err("Import cancelled.".to_string());
        }
        // A hard deadline, and a stall deadline: it reports pages as it goes, so no report for
        // this long means it is stuck (it used to wait for it for ever).
        if started.elapsed() > DOCLING_MAX_TIME || last_output.elapsed() > DOCLING_STALL_TIME {
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            let _ = reader.join();
            return Err("Docling stopped responding and was ended. Try the file again, or import it another way.".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(format!("could not wait for Docling: {e}")),
        }
    };
    let _ = reader.join();
    while let Ok(chunk) = rx.try_recv() {
        log.push_str(&String::from_utf8_lossy(&chunk));
    }
    if !status.success() {
        let tail: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty() && !l.chars().all(|c| c == '.')).collect();
        let tail = tail[tail.len().saturating_sub(4)..].join("\n");
        scanmaster_core::logging::log_warn("Docling", &format!("exit {:?}: {log}", status.code()));
        return Err(format!("Docling could not convert this file (exit code {}).\n{tail}", status.code().unwrap_or(-1)));
    }

    let json_name = Path::new(input_name).with_extension("json");
    let json = std::fs::read_to_string(work.join(json_name)).map_err(|e| format!("Docling produced no output: {e}"))?;
    let dict_root = crate::spell_checker::SpellChecker::default_dictionary_root(&crate::app_paths::AppPaths::resolve().map(|p| p.home_directory).unwrap_or_else(|_| root.parent().and_then(Path::parent).unwrap_or(root).to_path_buf()));
    let checker = crate::spell_checker::SpellChecker::new(language, &dict_root);
    let is_word = |w: &str| checker.check(w);
    let is_word: Option<scanmaster_core::docling_json::IsWord> = if checker.available() { Some(&is_word) } else { None };
    scanmaster_core::docling_json::import_docling_json(&json, title, is_word)
}

/// The longest a conversion may take, and the longest it may go without reporting anything.
const DOCLING_MAX_TIME: Duration = Duration::from_secs(6 * 60 * 60);
const DOCLING_STALL_TIME: Duration = Duration::from_secs(30 * 60);

fn unique_suffix() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// Turns docling-rs's stderr into page progress: the page count from
/// "start: … (N pages)", then ten pages per '.'.
#[derive(Default)]
struct StderrProgress {
    pending: String,
    total: Option<u32>,
    dots: u32,
}

impl StderrProgress {
    fn feed(&mut self, text: &str) -> Option<(u32, u32)> {
        let before = (self.total, self.dots);
        self.pending.push_str(text);
        while let Some(pos) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=pos).collect();
            self.line(line.trim_end());
        }
        // Dots arrive without a newline until the document is finished.
        if self.total.is_some() && !self.pending.is_empty() && self.pending.chars().all(|c| c == '.') {
            self.dots += self.pending.len() as u32;
            self.pending.clear();
        }
        let total = self.total?;
        ((self.total, self.dots) != before).then(|| ((self.dots * 10).min(total), total))
    }

    fn line(&mut self, line: &str) {
        if line.starts_with("start:") {
            // "(66 pages)" / "(1 page)"
            if let Some(open) = line.rfind('(') {
                let n: String = line[open + 1..].chars().take_while(char::is_ascii_digit).collect();
                self.total = n.parse().ok();
            }
        } else if self.total.is_some() && !line.is_empty() && line.chars().all(|c| c == '.') {
            self.dots += line.len() as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StderrProgress;

    #[test]
    fn stderr_progress_reads_the_page_count_then_ten_pages_per_dot() {
        let mut p = StderrProgress::default();
        assert_eq!(p.feed("start: C:\\x\\document.pdf (66 pages)\n"), Some((0, 66)));
        assert_eq!(p.feed(".."), Some((20, 66)));
        assert_eq!(p.feed(""), None, "nothing new");
        assert_eq!(p.feed("....\n"), Some((60, 66)));
        assert_eq!(p.feed(".\nok: C:\\x\\document.pdf -> out.json (27s)\n"), Some((66, 66)), "capped at the total");
    }

    #[test]
    fn stderr_progress_handles_a_one_page_document_and_split_chunks() {
        let mut p = StderrProgress::default();
        assert_eq!(p.feed("start: a.pdf (1 pa"), None);
        assert_eq!(p.feed("ge)\n"), Some((0, 1)));
    }
}
