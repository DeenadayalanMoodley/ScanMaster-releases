//! CHM (Compiled HTML Help) import - port of `ChmImporter.cs`.
//!
//! Strategy, identical to the C# original: decompile the `.chm` to a temp
//! folder using Windows' own built-in `hh.exe` (ships with every Windows
//! install), then parse the resulting `.hhc` Table-of-Contents file to
//! build the page list and TOC hierarchy, importing each extracted HTML
//! page through the already-built `scanmaster_core::html::import_html` -
//! the same "spine items + nav structure" treatment as the EPUB importer.
//!
//! This is real, Windows-only, external-process-dependent logic (shells
//! out to `hh.exe`, manages a temp directory) - the same class of
//! Windows-API dependency that keeps RTF import in `scanmaster-app`
//! (via `RICHEDIT50W`) rather than in the OS-independent `scanmaster-core`
//! crate, so this module lives here too, not in `scanmaster-core`.
//!
//! Deliberate, flagged simplifications vs. the C# original:
//! - `.hhc` files are decoded via `String::from_utf8_lossy`, not the
//!   system's default ANSI code page (`Encoding.Default` in the C# code).
//!   Most `.hhc` files produced by modern tooling are plain ASCII or UTF-8
//!   in practice; a legacy non-English `.hhc` saved in a local ANSI
//!   codepage is the narrow real gap this leaves, not chased further here
//!   (would need `encoding_rs` or a Win32 `MultiByteToWideChar` call for a
//!   single rarely-hit file).
//! - The decompile timeout kills only the immediate `hh.exe` process, not
//!   a full process tree (`Process.Kill(entireProcessTree: true)` in C#) -
//!   `hh.exe` itself doesn't spawn children in practice, so this is a
//!   narrow, not-expected-to-matter difference, not a silently dropped
//!   safety measure.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use scanmaster_core::{Block, BlockType, Document, DocumentMetadata, Page, TocEntry};

const HH_EXE_PATH: &str = r"C:\Windows\hh.exe";
const DECOMPILE_TIMEOUT: Duration = Duration::from_secs(30);

pub fn import_chm(chm_path: &Path, title: &str) -> Result<Document, String> {
    if !Path::new(HH_EXE_PATH).exists() {
        return Err(
            "Windows Help viewer (hh.exe) was not found. Ensure you are running Windows with Windows Help installed."
                .to_string(),
        );
    }

    let temp_dir = std::env::temp_dir().join(format!("sm_chm_{}", random_hex()));
    std::fs::create_dir_all(&temp_dir).map_err(|e| format!("failed to create temp dir: {e}"))?;
    // Best-effort cleanup on every exit path (success, early return, or
    // `?` propagation) - mirrors the C# `finally { Directory.Delete(...) }`.
    let _cleanup = TempDirGuard(temp_dir.clone());

    decompile_chm(chm_path, &temp_dir)?;
    build_document(chm_path, &temp_dir, title)
}

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn random_hex() -> String {
    use std::hash::{Hash, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().hash(&mut hasher);
    std::process::id().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

// ---------------------------------------------------------------------------
// Decompile step - runs `hh.exe -decompile <outDir> <chmFile>`
// ---------------------------------------------------------------------------

fn decompile_chm(chm_path: &Path, output_dir: &Path) -> Result<(), String> {
    // Files downloaded from the internet carry a Zone.Identifier alternate
    // data stream that Windows sets to "internet zone"; `hh.exe` checks this
    // stream and silently produces no output for blocked files. Reading the
    // bytes and writing them out fresh (not a raw filesystem copy, which on
    // Windows may itself preserve alternate streams) strips it, unblocking
    // the file for `hh.exe` without modifying the original.
    let bytes = std::fs::read(chm_path).map_err(|e| format!("failed to read {}: {e}", chm_path.display()))?;
    let temp_chm = std::env::temp_dir().join(format!("sm_{}.chm", random_hex()));
    {
        let mut f = std::fs::File::create(&temp_chm).map_err(|e| format!("failed to create temp .chm: {e}"))?;
        f.write_all(&bytes).map_err(|e| format!("failed to write temp .chm: {e}"))?;
    }
    let result = run_hh_decompile(&temp_chm, output_dir);
    let _ = std::fs::remove_file(&temp_chm);
    result
}

fn run_hh_decompile(chm_path: &Path, output_dir: &Path) -> Result<(), String> {
    // Trim a trailing separator - some hh.exe versions mishandle it when
    // followed by a quoted argument, matching the C# original's own
    // defensive `TrimEnd`.
    let output_dir_arg = output_dir.to_string_lossy().trim_end_matches(['\\', '/']).to_string();

    let mut child = Command::new(HH_EXE_PATH)
        .arg("-decompile")
        .arg(&output_dir_arg)
        .arg(chm_path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start hh.exe: {e}"))?;

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if start.elapsed() > DECOMPILE_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("CHM decompile timed out after 30 seconds.".to_string());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("failed to wait on hh.exe: {e}")),
        }
    };
    let _ = status;

    // hh.exe sometimes returns a non-zero exit code even on full success, so
    // only fail if no files actually appeared in the output directory.
    let has_output = std::fs::read_dir(output_dir).map(|mut d| d.next().is_some()).unwrap_or(false);
    if !has_output {
        let mut stderr_text = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            use std::io::Read;
            let _ = stderr.read_to_string(&mut stderr_text);
        }
        return Err(format!(
            "CHM decompile produced no output files. Try right-clicking the file -> Properties -> Unblock if it was downloaded from the internet.\nhh.exe stderr: {stderr_text}"
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Document builder
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct TocPageEntry {
    title: String,
    file_path: String,
    anchor: Option<String>,
    level: i32,
}

fn build_document(chm_path: &Path, temp_dir: &Path, title: &str) -> Result<Document, String> {
    let title = if title.is_empty() {
        chm_path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string()
    } else {
        title.to_string()
    };

    let file_index = build_filename_index(temp_dir);
    let hhc_file = find_hhc_file(temp_dir);
    let toc_entries = match &hhc_file {
        Some(hhc) => parse_hhc(hhc, temp_dir, &file_index),
        None => fallback_html_list(temp_dir),
    };

    // Only the first toc_entries occurrence of each file path becomes a page -
    // collect that ordered, deduplicated list first so the actual bottleneck
    // (parsing potentially thousands of independent HTML files) can run in
    // parallel below with no ordering dependency between files.
    let mut unique_files: Vec<&str> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for e in &toc_entries {
        if e.file_path.is_empty() {
            continue;
        }
        if seen.insert(e.file_path.to_lowercase()) {
            unique_files.push(&e.file_path);
        }
    }

    // Real perf fix (found live: PyWin32.chm, 4,219 unique pages, took ~145s
    // one file at a time on this single background thread - most of it idle
    // CPU-wise, waiting on disk reads one at a time). Each file's read+parse
    // is fully independent, so a bounded worker pool processes them in
    // parallel - same `thread::scope` + atomic work-stealing index pattern
    // `audio_export_runner::render_chapters_parallel` already uses in this
    // codebase for its own embarrassingly-parallel per-item work.
    let degree = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(unique_files.len().max(1));
    let next_index = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<Vec<Block>>>> =
        (0..unique_files.len()).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..degree {
            scope.spawn(|| loop {
                let i = next_index.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= unique_files.len() {
                    break;
                }
                let blocks = import_html_page(unique_files[i], &title);
                *results[i].lock().unwrap() = Some(blocks);
            });
        }
    });

    let mut file_to_page_index: std::collections::HashMap<String, i32> = std::collections::HashMap::new();
    let mut pages: Vec<Page> = Vec::new();

    for (i, file_path) in unique_files.iter().enumerate() {
        let page_blocks = results[i].lock().unwrap().take().unwrap_or_default();
        if page_blocks.is_empty() {
            continue;
        }

        if let Some(last) = pages.last_mut() {
            last.blocks.push(Block { block_kind: BlockType::Break, ..Default::default() });
        }

        let page_index = pages.len() as i32;
        pages.push(Page { number: pages.len() as i32 + 1, blocks: page_blocks, ..Default::default() });
        file_to_page_index.insert(file_path.to_lowercase(), page_index);
    }

    if pages.is_empty() {
        pages.push(Page { number: 1, ..Default::default() });
    }

    let toc = build_toc_hierarchy(&toc_entries, &file_to_page_index);

    Ok(Document {
        metadata: DocumentMetadata { title, ..Default::default() },
        pages,
        table_of_contents: if toc.is_empty() { None } else { Some(toc) },
        ..Default::default()
    })
}

fn import_html_page(html_path: &str, title: &str) -> Vec<Block> {
    let Ok(bytes) = std::fs::read(html_path) else { return Vec::new() };
    let html = String::from_utf8_lossy(&bytes);
    let doc = scanmaster_core::html::import_html(&html, title);
    doc.pages.into_iter().next().map(|p| p.blocks).unwrap_or_default()
}

fn find_hhc_file(temp_dir: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, found: &mut Option<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            if found.is_some() {
                return;
            }
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("hhc")) {
                *found = Some(path);
            }
        }
    }
    let mut found = None;
    walk(temp_dir, &mut found);
    found
}

// ---------------------------------------------------------------------------
// .hhc TOC parser - `.hhc` is not valid XML/HTML (unclosed `<param>` tags,
// no well-formedness guarantees), so this is a direct port of the C#
// original's own forward character-scan rather than any XML parser.
// ---------------------------------------------------------------------------

fn parse_hhc(hhc_path: &Path, temp_dir: &Path, file_index: &std::collections::HashMap<String, String>) -> Vec<TocPageEntry> {
    let Ok(bytes) = std::fs::read(hhc_path) else { return Vec::new() };
    let content = String::from_utf8_lossy(&bytes);
    let chars: Vec<char> = content.chars().collect();

    let mut result = Vec::new();
    let mut depth: i32 = 0;
    let mut pos = 0usize;

    while pos < chars.len() {
        let Some(next) = find_char(&chars, pos, '<') else { break };
        let Some(tag_end) = find_any(&chars, next + 1, &['>', ' ', '\r', '\n', '\t']) else { break };
        let tag: String = chars[(next + 1)..tag_end].iter().collect::<String>().trim().to_uppercase();

        if tag == "UL" {
            depth += 1;
            pos = tag_end + 1;
            continue;
        }
        if tag == "/UL" {
            if depth > 0 {
                depth -= 1;
            }
            pos = tag_end + 1;
            continue;
        }
        if tag.starts_with("OBJECT") {
            const CLOSE: &str = "</object>";
            if let Some(close_tag) = find_ci_chars(&chars, next, CLOSE) {
                let block: String = chars[next..(close_tag + CLOSE.len())].iter().collect();
                if let Some(entry) = parse_object_block(&block, depth, temp_dir, file_index) {
                    result.push(entry);
                }
                pos = close_tag + CLOSE.len();
                continue;
            } else {
                pos = next + 1;
                continue;
            }
        }
        pos = tag_end + 1;
    }

    result
}

fn find_char(chars: &[char], from: usize, needle: char) -> Option<usize> {
    chars[from..].iter().position(|&c| c == needle).map(|i| i + from)
}
fn find_any(chars: &[char], from: usize, needles: &[char]) -> Option<usize> {
    chars[from..].iter().position(|c| needles.contains(c)).map(|i| i + from)
}
/// Case-insensitive (ASCII) search for `needle` in `chars` starting at `from`.
///
/// Real bug fixed here (found live: a 1.2 MB real-world `.hhc` with ~7,000
/// `<OBJECT>` entries pegged one CPU core at ~100% for 8+ minutes and never
/// finished): the previous approach, `chars[next..].iter().collect::<String>()`
/// then `.to_lowercase().find(...)`, allocated and lowercased the ENTIRE REST
/// OF THE FILE on every single `<OBJECT>` tag, regardless of how close its
/// matching `</object>` actually was - O(entries x remaining-file-size), i.e.
/// quadratic in file size. This scans forward directly over the existing
/// `chars` slice with no allocation, so the whole parse is linear again.
fn find_ci_chars(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let needle_lower: Vec<char> = needle.chars().map(|c| c.to_ascii_lowercase()).collect();
    if needle_lower.is_empty() || from >= chars.len() {
        return None;
    }
    let last_start = chars.len().checked_sub(needle_lower.len())?;
    'outer: for start in from..=last_start {
        for (i, &nc) in needle_lower.iter().enumerate() {
            if chars[start + i].to_ascii_lowercase() != nc {
                continue 'outer;
            }
        }
        return Some(start);
    }
    None
}

/// Extracts `<param name="..." value="...">` pairs from one `<object>...
/// </object>` block via plain substring scanning (no `regex` dependency
/// needed for this narrow, very regular shape).
fn parse_object_block(
    block: &str,
    depth: i32,
    temp_dir: &Path,
    file_index: &std::collections::HashMap<String, String>,
) -> Option<TocPageEntry> {
    let mut name: Option<String> = None;
    let mut local: Option<String> = None;

    let lower = block.to_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("<param") {
        let start = search_from + rel;
        let Some(tag_end_rel) = lower[start..].find('>') else { break };
        let tag_end = start + tag_end_rel;
        let tag_text = &block[start..=tag_end];

        if let Some(v) = extract_attr(tag_text, "name") {
            if v.eq_ignore_ascii_case("Name") {
                name = extract_attr(tag_text, "value");
            } else if v.eq_ignore_ascii_case("Local") {
                local = extract_attr(tag_text, "value");
            }
        }
        search_from = tag_end + 1;
    }

    let name = name?.trim().to_string();
    let local = local?.trim().to_string();
    if name.is_empty() || local.is_empty() {
        return None;
    }

    let (file_ref, anchor) = match local.split_once('#') {
        Some((f, a)) => (f, Some(a.to_string())),
        None => (local.as_str(), None),
    };

    let full_path = resolve_html_path(file_ref, temp_dir, file_index);

    Some(TocPageEntry {
        title: name,
        file_path: full_path.unwrap_or_default(),
        anchor: anchor.filter(|a| !a.is_empty()),
        level: depth.max(1),
    })
}

/// Extracts an attribute's quoted value from a tag's raw text, matching by
/// attribute name case-insensitively (mirrors the C# original's
/// `name="(?<name>[^"]+)"\s+value="(?<value>[^"]*)"` regex without a real
/// regex engine).
fn extract_attr(tag_text: &str, attr_name: &str) -> Option<String> {
    let lower = tag_text.to_lowercase();
    let needle = format!("{}=", attr_name.to_lowercase());
    let idx = lower.find(&needle)?;
    let after = &tag_text[idx + needle.len()..];
    let after_trimmed = after.trim_start();
    let quote = after_trimmed.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &after_trimmed[1..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_string())
}

/// Real bug fixed here (found live: PyWin32.chm's `.hhc` gives every single
/// entry's `Local` value in the standard ms-its form
/// `mk:@MSITStore:PyWin32.chm::/PyWin32.html`, not a plain relative path).
/// Without stripping the scheme, the direct join+canonicalize below always
/// failed, so EVERY entry (4,255 of them) fell through to the filename-only
/// fallback - which, before the `file_index` fix just below, re-walked the
/// entire extraction tree (6,795 files) per entry: confirmed live at 471s
/// just to resolve paths for one CHM. Stripping the scheme up to the last
/// "::" (the archive-internal path always follows it) restores the fast,
/// non-recursive direct path for the common case.
fn resolve_html_path(href: &str, temp_dir: &Path, file_index: &std::collections::HashMap<String, String>) -> Option<String> {
    if href.is_empty() {
        return None;
    }
    let href = href.rsplit_once("::").map(|(_, after)| after).unwrap_or(href);
    let rel = href.replace('/', "\\").trim_start_matches('\\').to_string();

    let direct = temp_dir.join(&rel);
    if let Ok(canon_direct) = direct.canonicalize() {
        if let Ok(canon_root) = temp_dir.canonicalize() {
            if canon_direct.starts_with(&canon_root) && canon_direct.is_file() {
                return Some(canon_direct.to_string_lossy().to_string());
            }
        }
    }

    // Search by filename only (some CHMs use absolute or MSITStore-style hrefs
    // whose implied relative path doesn't match the real extracted layout).
    let file_name = Path::new(&rel).file_name()?.to_str()?.to_string();
    file_index.get(&file_name.to_lowercase()).cloned()
}

/// One-time index of every extracted file's lowercase filename -> full path,
/// built once per import. Defense in depth alongside the scheme-prefix fix
/// above: even if some other CHM's hrefs still miss the direct path for many
/// entries, `resolve_html_path`'s fallback lookup stays O(1) per entry
/// instead of re-walking the whole extraction tree (which is what actually
/// made PyWin32.chm's import take 8 minutes - see that function's own doc
/// comment).
fn build_filename_index(temp_dir: &Path) -> std::collections::HashMap<String, String> {
    let mut index = std::collections::HashMap::new();
    fn walk(dir: &Path, index: &mut std::collections::HashMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, index);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                index.entry(name.to_lowercase()).or_insert_with(|| path.to_string_lossy().to_string());
            }
        }
    }
    walk(temp_dir, &mut index);
    index
}

// ---------------------------------------------------------------------------
// Fallback - no .hhc found, import all HTML files alphabetically
// ---------------------------------------------------------------------------

fn fallback_html_list(temp_dir: &Path) -> Vec<TocPageEntry> {
    let mut files = Vec::new();
    collect_html_files(temp_dir, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|f| TocPageEntry {
            title: Path::new(&f).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string(),
            file_path: f,
            anchor: None,
            level: 1,
        })
        .collect()
}

fn collect_html_files(dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_html_files(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.to_lowercase().starts_with("htm"))
        {
            out.push(path.to_string_lossy().to_string());
        }
    }
}

// ---------------------------------------------------------------------------
// Build TocEntry hierarchy from the flat list
// ---------------------------------------------------------------------------

/// Builds the `TocEntry` tree from the flat, level-tagged entry list.
/// Uses an arena (`Vec<MutableToc>` indexed by `usize`, children stored as
/// index lists) rather than a real nested-reference tree - Rust can't hold
/// simultaneous mutable references to an ancestor and its just-created
/// child the way C#'s reference-typed `MutableToc` can, so parent/child
/// links are indices into one flat `Vec` instead, walked once at the end to
/// assemble the real (owned, non-circular) `TocEntry` tree top-down.
fn build_toc_hierarchy(entries: &[TocPageEntry], file_to_page_index: &std::collections::HashMap<String, i32>) -> Vec<TocEntry> {
    struct MutableToc {
        title: String,
        level: i32,
        page_index: i32,
        heading_text: Option<String>,
        children: Vec<usize>,
    }

    let mut arena: Vec<MutableToc> = Vec::new();
    let mut root_indices: Vec<usize> = Vec::new();
    // Stack of (level, arena-index) ancestors of the entry currently being
    // placed - mirrors the C# original's own `(Level, MutableToc)` stack.
    let mut stack: Vec<(i32, usize)> = Vec::new();

    for e in entries {
        if e.file_path.is_empty() {
            continue;
        }
        let Some(&page_idx) = file_to_page_index.get(&e.file_path.to_lowercase()) else { continue };

        let idx = arena.len();
        arena.push(MutableToc {
            title: e.title.clone(),
            level: e.level,
            page_index: page_idx,
            heading_text: e.anchor.clone().filter(|a| !a.is_empty()).or_else(|| Some(e.title.clone())),
            children: Vec::new(),
        });

        while stack.last().is_some_and(|(lvl, _)| *lvl >= e.level) {
            stack.pop();
        }

        match stack.last() {
            Some(&(_, parent_idx)) => arena[parent_idx].children.push(idx),
            None => root_indices.push(idx),
        }

        stack.push((e.level, idx));
    }

    fn to_toc_entry(arena: &[MutableToc], idx: usize) -> TocEntry {
        let node = &arena[idx];
        let children: Vec<TocEntry> = node.children.iter().map(|&c| to_toc_entry(arena, c)).collect();
        TocEntry {
            title: node.title.clone(),
            level: node.level,
            page_index: node.page_index,
            heading_text: node.heading_text.clone(),
            children: if children.is_empty() { None } else { Some(children) },
        }
    }

    root_indices.iter().map(|&i| to_toc_entry(&arena, i)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sm_chm_test_{name}_{}", random_hex()));
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    /// Real bug regression: a large `.hhc` with many `<OBJECT>` entries used
    /// to take O(entries x file-size) because each entry's search for its
    /// closing tag re-scanned (and reallocated/lowercased) the rest of the
    /// file. 6,000 entries in a ~1 MB file used to peg a CPU core for
    /// minutes; this must now finish well under a second.
    #[test]
    fn parse_hhc_stays_linear_on_many_entries() {
        let dir = temp_test_dir("perf");
        let mut hhc = String::from("<UL>\n");
        const N: usize = 6000;
        for i in 0..N {
            hhc.push_str(&format!(
                "<LI> <OBJECT type=\"text/sitemap\">\n<param name=\"Name\" value=\"Page {i}\">\n<param name=\"Local\" value=\"p{i}.htm\">\n</OBJECT>\n"
            ));
        }
        hhc.push_str("</UL>\n");
        let hhc_path = dir.join("toc.hhc");
        std::fs::write(&hhc_path, &hhc).unwrap();

        let index = build_filename_index(&dir);
        let start = std::time::Instant::now();
        let entries = parse_hhc(&hhc_path, &dir, &index);
        let elapsed = start.elapsed();

        assert_eq!(entries.len(), N);
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "parse_hhc took {elapsed:?} for {N} entries - looks quadratic again"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real bug regression: the per-page HTML parse loop was parallelized
    /// (thread::scope + a work-stealing index) for speed, which must not
    /// disturb page order or the "first occurrence wins" dedup semantics -
    /// both are user-visible (reading/TOC order, which page a repeated TOC
    /// entry points to).
    #[test]
    fn build_document_keeps_page_order_and_dedup_under_parallel_import() {
        let dir = temp_test_dir("order");
        const N: usize = 40;
        let mut hhc = String::from("<UL>\n");
        for i in 0..N {
            std::fs::write(dir.join(format!("p{i}.htm")), format!("<html><body><p>Page {i} body</p></body></html>")).unwrap();
            hhc.push_str(&format!(
                "<LI> <OBJECT type=\"text/sitemap\">\n<param name=\"Name\" value=\"Page {i}\">\n<param name=\"Local\" value=\"p{i}.htm\">\n</OBJECT>\n"
            ));
            if i == 5 {
                // A repeated reference to an already-seen file (real CHMs do this -
                // e.g. an index page also listed under a topic) must map to the SAME
                // page, not create a second one or disturb page 5's position.
                hhc.push_str(
                    "<LI> <OBJECT type=\"text/sitemap\">\n<param name=\"Name\" value=\"Page 5 again\">\n<param name=\"Local\" value=\"p5.htm\">\n</OBJECT>\n",
                );
            }
        }
        hhc.push_str("</UL>\n");
        std::fs::write(dir.join("toc.hhc"), &hhc).unwrap();

        let doc = build_document(Path::new("Fake.chm"), &dir, "").expect("build_document");
        assert_eq!(doc.pages.len(), N, "one page per unique file, duplicate reference must not add a page");
        for (i, page) in doc.pages.iter().enumerate() {
            let text: String = page.blocks.iter().flat_map(|b| b.runs.iter()).map(|r| r.text.as_str()).collect();
            assert!(text.contains(&format!("Page {i} body")), "page {i} has wrong content: {text:?}");
        }

        // The repeated TOC entry for p5.htm must resolve to the SAME page as the
        // original "Page 5" entry, not a separate/duplicate one.
        let toc = doc.table_of_contents.expect("toc");
        let page5_entries: Vec<i32> = toc.iter().filter(|e| e.title.starts_with("Page 5")).map(|e| e.page_index).collect();
        assert_eq!(page5_entries, vec![5, 5], "both 'Page 5' TOC entries must point at the same page index");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_attr_reads_quoted_value_case_insensitively() {
        let tag = r#"<param name="Local" value="chapter1.htm#s1">"#;
        assert_eq!(extract_attr(tag, "name").as_deref(), Some("Local"));
        assert_eq!(extract_attr(tag, "VALUE").as_deref(), Some("chapter1.htm#s1"));
        assert_eq!(extract_attr(tag, "missing"), None);
    }

    #[test]
    fn parse_hhc_builds_flat_entries_with_levels_and_anchors() {
        let dir = temp_test_dir("parse");
        std::fs::write(dir.join("chapter1.htm"), "<html><body><h1>One</h1></body></html>").unwrap();
        std::fs::write(dir.join("chapter2.htm"), "<html><body><h1>Two</h1></body></html>").unwrap();

        let hhc = r#"<UL>
    <LI> <OBJECT type="text/sitemap">
        <param name="Name" value="Chapter 1">
        <param name="Local" value="chapter1.htm">
        </OBJECT>
    <UL>
        <LI> <OBJECT type="text/sitemap">
            <param name="Name" value="Section 1.1">
            <param name="Local" value="chapter1.htm#s1">
            </OBJECT>
    </UL>
    <LI> <OBJECT type="text/sitemap">
        <param name="Name" value="Chapter 2">
        <param name="Local" value="chapter2.htm">
        </OBJECT>
</UL>"#;
        let hhc_path = dir.join("toc.hhc");
        std::fs::write(&hhc_path, hhc).unwrap();

        let index = build_filename_index(&dir);
        let entries = parse_hhc(&hhc_path, &dir, &index);
        assert_eq!(entries.len(), 3);

        assert_eq!(entries[0].title, "Chapter 1");
        assert_eq!(entries[0].level, 1);
        assert!(entries[0].file_path.ends_with("chapter1.htm"));
        assert_eq!(entries[0].anchor, None);

        assert_eq!(entries[1].title, "Section 1.1");
        assert_eq!(entries[1].level, 2);
        assert!(entries[1].file_path.ends_with("chapter1.htm"));
        assert_eq!(entries[1].anchor.as_deref(), Some("s1"));

        assert_eq!(entries[2].title, "Chapter 2");
        assert_eq!(entries[2].level, 1);
        assert!(entries[2].file_path.ends_with("chapter2.htm"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_toc_hierarchy_nests_by_level() {
        let entries = vec![
            TocPageEntry { title: "Chapter 1".to_string(), file_path: "a.htm".to_string(), anchor: None, level: 1 },
            TocPageEntry { title: "Section 1.1".to_string(), file_path: "a.htm".to_string(), anchor: Some("s1".to_string()), level: 2 },
            TocPageEntry { title: "Chapter 2".to_string(), file_path: "b.htm".to_string(), anchor: None, level: 1 },
        ];
        let mut file_to_page_index = std::collections::HashMap::new();
        file_to_page_index.insert("a.htm".to_string(), 0);
        file_to_page_index.insert("b.htm".to_string(), 1);

        let toc = build_toc_hierarchy(&entries, &file_to_page_index);
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].title, "Chapter 1");
        assert_eq!(toc[0].page_index, 0);
        let children = toc[0].children.as_ref().expect("Chapter 1 has children");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].title, "Section 1.1");
        assert_eq!(children[0].heading_text.as_deref(), Some("s1"));
        assert!(children[0].children.is_none());

        assert_eq!(toc[1].title, "Chapter 2");
        assert_eq!(toc[1].page_index, 1);
        assert!(toc[1].children.is_none());
    }

    #[test]
    fn resolve_html_path_finds_direct_relative_and_by_filename_fallback() {
        let dir = temp_test_dir("resolve");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("page.htm"), "content").unwrap();
        let index = build_filename_index(&dir);

        // Direct relative path.
        let direct = resolve_html_path("sub/page.htm", &dir, &index).expect("direct resolve");
        assert!(direct.ends_with("page.htm"));

        // Filename-only fallback (e.g. an absolute-looking href in the CHM).
        let by_name = resolve_html_path("/some/other/page.htm", &dir, &index).expect("filename fallback");
        assert!(by_name.ends_with("page.htm"));

        // ms-its/MSITStore-style href (real bug: PyWin32.chm's .hhc uses this
        // form for every entry - the archive-internal path follows the last "::").
        let msits = resolve_html_path("mk:@MSITStore:some.chm::/sub/page.htm", &dir, &index)
            .expect("ms-its resolve");
        assert!(msits.ends_with("page.htm"));

        assert_eq!(resolve_html_path("", &dir, &index), None);
        assert_eq!(resolve_html_path("nonexistent.htm", &dir, &index), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fallback_html_list_collects_and_sorts_all_html_files() {
        let dir = temp_test_dir("fallback");
        std::fs::write(dir.join("z.htm"), "z").unwrap();
        std::fs::write(dir.join("a.html"), "a").unwrap();
        std::fs::write(dir.join("notes.txt"), "not html").unwrap();

        let entries = fallback_html_list(&dir);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].file_path.ends_with("a.html"));
        assert!(entries[1].file_path.ends_with("z.htm"));
        assert_eq!(entries[0].level, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
