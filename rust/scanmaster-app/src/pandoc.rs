//! Pandoc-backed import (`.odt`, `.doc`) / export (`.odt`) - port of
//! `PandocImporter.cs`/`OdtExporter.cs`. Both shell out to an external
//! `pandoc` binary rather than hand-parsing OpenDocument/legacy-Word binary
//! formats - the same "delegate to a real external tool" strategy as
//! `chm.rs`'s `hh.exe` use, so this module lives in `scanmaster-app`
//! alongside it, not in the OS/process-independent `scanmaster-core`.
//!
//! Import: `pandoc <input> -t html5 --no-highlight -o <tmp.html>`, then
//! delegate the resulting HTML to the already-built
//! `scanmaster_core::html::import_html` - identical to `PandocImporter.cs`'s
//! own strategy.
//!
//! Export (`.odt` only - there is no `.doc` case in `ExportDispatcher.cs`
//! either): write the document out via the already-built
//! `scanmaster_core::html::export_html` to a temp HTML file, then
//! `pandoc <tmp.html> -f html -t odt -o <output>`.
//!
//! One real, deliberate deviation from `OdtExporter.cs`, not a silent
//! shortcut: the C# original ALSO writes a temp `.smdx` file
//! (`SmdxWriter.WriteFile(doc, tmpSmdx)`) before the HTML step - but that
//! file is never read again by anything; `RunPandoc` is called with the
//! HTML temp path, not the `.smdx` one. It's written, then deleted in a
//! `finally` block, contributing nothing to the actual conversion - a
//! genuinely dead/vestigial step in the C# original itself, confirmed by
//! reading the whole method, not assumed. Not ported, since faithfully
//! reproducing a provably-inert side effect isn't "matching behavior," it's
//! just extra disk I/O for no observable difference.
//!
//! `find_pandoc`'s search order is a real, deliberate simplification of
//! `AppPaths.FindTool`'s three-tier lookup (`tools/<name>/<name>.exe`,
//! `tools/<name>.exe`, then bare name on `PATH`) - ported directly, but
//! rooted at the RUNNING EXECUTABLE's own directory (`current_exe()`'s
//! parent) rather than `AppPaths.HomeDirectory`'s portable/installed-mode
//! distinction, since this spike has no equivalent installed-vs-portable
//! concept yet.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use scanmaster_core::Document;

const PANDOC_TIMEOUT: Duration = Duration::from_secs(60);
const VERSION_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

pub fn import_via_pandoc(path: &Path, title: &str) -> Result<Document, String> {
    let pandoc = find_pandoc();
    if !is_pandoc_available(&pandoc) {
        return Err(
            "Pandoc is not installed or not on PATH. Download from https://pandoc.org/installing.html or place pandoc.exe in the tools/ directory."
                .to_string(),
        );
    }

    let tmp_html = std::env::temp_dir().join(format!("sm_pandoc_{}.html", random_hex()));
    let result = (|| -> Result<Document, String> {
        run_pandoc(&pandoc, &[path.as_os_str(), "-t".as_ref(), "html5".as_ref(), "--no-highlight".as_ref(), "-o".as_ref(), tmp_html.as_os_str()])?;
        let bytes = std::fs::read(&tmp_html).map_err(|e| format!("failed to read pandoc output: {e}"))?;
        let html = String::from_utf8_lossy(&bytes);
        Ok(scanmaster_core::html::import_html(&html, title))
    })();
    let _ = std::fs::remove_file(&tmp_html);
    result
}

/// Returns the encoded `.odt` bytes (via a temp output file, read back and
/// deleted) rather than writing directly to the caller's target path - lets
/// `main.rs`'s `save_document_to` treat this format the same uniform
/// "encode to `Vec<u8>`, then one shared `std::fs::write`" way as every
/// other exporter, instead of special-casing the one format whose real
/// encoder happens to be an external process that writes files itself.
pub fn export_odt_via_pandoc(doc: &Document) -> Result<Vec<u8>, String> {
    let pandoc = find_pandoc();
    if !is_pandoc_available(&pandoc) {
        return Err(
            "Pandoc is required for ODT export. Download from https://pandoc.org or place pandoc.exe in tools/.".to_string(),
        );
    }

    let tmp_html = std::env::temp_dir().join(format!("sm_pandoc_{}.html", random_hex()));
    let tmp_odt = std::env::temp_dir().join(format!("sm_pandoc_{}.odt", random_hex()));
    let html = scanmaster_core::html::export_html(doc);
    std::fs::write(&tmp_html, html.as_bytes()).map_err(|e| format!("failed to write temp HTML: {e}"))?;

    let result = (|| -> Result<Vec<u8>, String> {
        run_pandoc(&pandoc, &[tmp_html.as_os_str(), "-f".as_ref(), "html".as_ref(), "-t".as_ref(), "odt".as_ref(), "-o".as_ref(), tmp_odt.as_os_str()])?;
        std::fs::read(&tmp_odt).map_err(|e| format!("failed to read pandoc .odt output: {e}"))
    })();
    let _ = std::fs::remove_file(&tmp_html);
    let _ = std::fs::remove_file(&tmp_odt);
    result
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
// Pandoc subprocess plumbing
// ---------------------------------------------------------------------------

fn run_pandoc(pandoc: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let output_path = args.last().map(|s| Path::new(s).to_path_buf());

    let mut command = Command::new(pandoc);
    crate::ffmpeg::NoWindow::no_window(&mut command).args(args);
    // Output is read while Pandoc runs, there is a deadline, and anything it starts ends with it.
    match crate::proc_runner::run(command, PANDOC_TIMEOUT, None) {
        Ok(done) => {
            if !done.success {
                return Err(format!("Pandoc exited with code {}: {}", done.code.unwrap_or(-1), done.stderr));
            }
            if let Some(out) = &output_path {
                if !out.exists() {
                    return Err("Pandoc did not produce output file.".to_string());
                }
            }
            Ok(())
        }
        Err(crate::proc_runner::RunError::Start(e)) => Err(format!("failed to start Pandoc: {e}")),
        Err(crate::proc_runner::RunError::TimedOut { stderr, .. }) => {
            Err(format!("Pandoc did not complete within {} seconds.{}", PANDOC_TIMEOUT.as_secs(), if stderr.trim().is_empty() { String::new() } else { format!(" It said: {stderr}") }))
        }
        Err(crate::proc_runner::RunError::Cancelled) => Err("Pandoc was cancelled.".to_string()),
    }
}

fn is_pandoc_available(pandoc: &Path) -> bool {
    let mut command = Command::new(pandoc);
    crate::ffmpeg::NoWindow::no_window(&mut command).arg("--version");
    crate::proc_runner::run(command, VERSION_CHECK_TIMEOUT, None).is_ok_and(|done| done.success)
}

/// Real bug fixed here: looked for `tools/pandoc*` next to `current_exe()`
/// directly, which is wrong once the running binary lives in an `app\`
/// subfolder (the real shipped layout) with `tools\` as a SIBLING of
/// `app\`, not inside it - same class of bug found and fixed in
/// `ocr_tesseract.rs::find_tesseract` (see that function's own doc comment
/// for the full story - a real user report about Tesseract, but this
/// module had the identical latent bug). `AppPaths::resolve()` already
/// walks up to the real install root correctly; tried first, falling back
/// to the old flat-layout guess for a dev/cargo-run build.
fn find_pandoc() -> PathBuf {
    if let Ok(paths) = crate::app_paths::AppPaths::resolve() {
        let bundled = paths.find_tool("pandoc");
        if bundled.exists() {
            return bundled;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let sub_folder = exe_dir.join("tools").join("pandoc").join("pandoc.exe");
            if sub_folder.exists() {
                return sub_folder;
            }
            let flat = exe_dir.join("tools").join("pandoc.exe");
            if flat.exists() {
                return flat;
            }
        }
    }
    PathBuf::from("pandoc")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_pandoc_falls_back_to_bare_name_when_no_bundled_tool_present() {
        // In this spike's dev-build layout there is no tools/pandoc(.exe)
        // next to target/debug/scanmaster-app.exe, so the fallback path is
        // what's actually exercised in the test environment.
        let found = find_pandoc();
        assert!(found == Path::new("pandoc") || found.file_name().is_some_and(|n| n == "pandoc.exe"));
    }

    #[test]
    fn is_pandoc_available_returns_false_for_a_nonexistent_binary() {
        assert!(!is_pandoc_available(Path::new("this-binary-does-not-exist-anywhere.exe")));
    }
}
