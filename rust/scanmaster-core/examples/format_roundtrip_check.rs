//! Stability stress tool for the import/export paths this crate owns
//! (docx, epub, html, markdown, pdf, rtf, smdx - not chm, which is
//! `scanmaster-app`'s own module since it shells out to `hh.exe`, and not
//! odt, which only exists via `scanmaster-app`'s `pandoc.rs`).
//!
//! Built after finding and fixing two real quadratic bugs in the CHM
//! importer that only showed up on a genuinely large real file (a 1.2 MB
//! `.hhc`, never on the small synthetic fixtures unit tests use) - this
//! tool exists to run that same "does it survive a real, possibly large,
//! possibly messy real-world file" check against every other format this
//! crate imports and exports, on demand, without needing the whole app.
//!
//! Loads one real file (format detected from its extension), times the
//! import, then exports it to every OTHER writable format this crate
//! supports and re-imports each result where a reader exists - reporting
//! timings, block/character counts, and any error or panic. A silent hang
//! (no output for a long time) or a crash both count as a real finding,
//! the same as CHM's did; this is a stress probe, not a pass/fail gate, so
//! it prints what it sees rather than asserting.
//!
//! Usage:
//!   cargo run -p scanmaster-core --release --example format_roundtrip_check -- <path> [path...]

use std::path::Path;
use std::time::Instant;

use scanmaster_core::Document;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: format_roundtrip_check <path> [path...]");
        std::process::exit(2);
    }
    for path in &args {
        check_one(Path::new(path));
        println!();
    }
}

fn check_one(path: &Path) {
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled");
    println!("=== {} ===", path.display());

    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            println!("  FAILED to read file: {e}");
            return;
        }
    };
    println!("  file size: {} bytes", bytes.len());

    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let t0 = Instant::now();
    let doc = match ext.as_str() {
        "docx" => scanmaster_core::docx::read_docx(&bytes, title).map_err(|e| e.to_string()),
        "epub" => scanmaster_core::epub::read_epub(&bytes, title).map_err(|e| e.to_string()),
        "html" | "htm" => Ok(scanmaster_core::html::import_html(&String::from_utf8_lossy(&bytes), title)),
        "md" | "markdown" => Ok(scanmaster_core::markdown::import_markdown(&String::from_utf8_lossy(&bytes), title)),
        "pdf" => scanmaster_core::pdf::import_pdf(&bytes, title),
        "smdx" => scanmaster_core::smdx::read_smdx(&bytes).map_err(|e| e.to_string()),
        other => {
            println!("  unrecognised extension {other:?} - not one of this tool's formats");
            return;
        }
    };
    let import_elapsed = t0.elapsed();

    let doc = match doc {
        Ok(d) => {
            println!("  import ({ext}): {import_elapsed:?}, {} page(s), {} block(s)", d.pages.len(), block_count(&d));
            d
        }
        Err(e) => {
            println!("  import ({ext}) FAILED after {import_elapsed:?}: {e}");
            return;
        }
    };

    // Export to every writable format this crate supports, and re-import
    // where a reader exists, to exercise both directions.
    round_trip("html", &doc, |d| Ok::<_, String>(scanmaster_core::html::export_html(d).into_bytes()), |b| {
        Ok::<_, String>(scanmaster_core::html::import_html(&String::from_utf8_lossy(b), title))
    });
    round_trip("markdown", &doc, |d| Ok::<_, String>(scanmaster_core::markdown::export_markdown(d).into_bytes()), |b| {
        Ok::<_, String>(scanmaster_core::markdown::import_markdown(&String::from_utf8_lossy(b), title))
    });
    round_trip("rtf", &doc, |d| Ok::<_, String>(scanmaster_core::rtf::export_rtf(d).into_bytes()), |_| {
        Err("no core-level RTF importer (goes through RICHEDIT in the app)".to_string())
    });
    round_trip(
        "docx",
        &doc,
        |d| scanmaster_core::docx::write_docx(d).map_err(|e| e.to_string()),
        |b| scanmaster_core::docx::read_docx(b, title).map_err(|e| e.to_string()),
    );
    round_trip(
        "epub",
        &doc,
        |d| scanmaster_core::epub::write_epub(d).map_err(|e| e.to_string()),
        |b| scanmaster_core::epub::read_epub(b, title).map_err(|e| e.to_string()),
    );
    round_trip(
        "smdx",
        &doc,
        |d| scanmaster_core::smdx::write_smdx(d).map_err(|e| e.to_string()),
        |b| scanmaster_core::smdx::read_smdx(b).map_err(|e| e.to_string()),
    );
    round_trip("pdf", &doc, |d| scanmaster_core::pdf::export_pdf(d), |_| {
        Err("skipped: import_pdf is for scanned/real PDFs, not meant to re-read our own export".to_string())
    });
}

fn block_count(doc: &Document) -> usize {
    doc.pages.iter().map(|p| p.blocks.len()).sum()
}

fn char_count(doc: &Document) -> usize {
    doc.pages
        .iter()
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.runs)
        .map(|r| r.text.chars().count())
        .sum()
}

fn round_trip<E1: std::fmt::Display, E2: std::fmt::Display>(
    name: &str,
    doc: &Document,
    export: impl FnOnce(&Document) -> Result<Vec<u8>, E1>,
    reimport: impl FnOnce(&[u8]) -> Result<Document, E2>,
) {
    let t0 = Instant::now();
    let bytes = match export(doc) {
        Ok(b) => b,
        Err(e) => {
            println!("  export -> {name} FAILED after {:?}: {e}", t0.elapsed());
            return;
        }
    };
    let export_elapsed = t0.elapsed();
    println!("  export -> {name}: {export_elapsed:?}, {} bytes", bytes.len());

    let t1 = Instant::now();
    match reimport(&bytes) {
        Ok(reimported) => {
            let orig_chars = char_count(doc);
            let new_chars = char_count(&reimported);
            let delta_pct = if orig_chars == 0 {
                0.0
            } else {
                ((new_chars as f64 - orig_chars as f64) / orig_chars as f64 * 100.0).abs()
            };
            let flag = if delta_pct > 20.0 { "  <-- large character-count delta, worth a look" } else { "" };
            println!(
                "    re-import <- {name}: {:?}, {} page(s), {} block(s), {} chars (was {}, {delta_pct:.1}% delta){flag}",
                t1.elapsed(),
                reimported.pages.len(),
                block_count(&reimported),
                new_chars,
                orig_chars,
            );
        }
        Err(e) => println!("    re-import <- {name}: (skipped/failed) {e}"),
    }
}
