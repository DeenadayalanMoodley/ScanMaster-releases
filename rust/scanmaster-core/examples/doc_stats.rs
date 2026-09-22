//! Quick diagnostic: reports block/run/text statistics for a real imported
//! document, to understand why real content might cost more per block than
//! a synthetic approximation. Not a permanent tool - throwaway analysis.
//! Usage: cargo run -p scanmaster-core --release --example doc_stats -- <path>

fn main() {
    let path = std::env::args().nth(1).expect("usage: doc_stats <path>");
    let bytes = std::fs::read(&path).expect("read file");
    let title = std::path::Path::new(&path).file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled");
    let doc = scanmaster_core::epub::read_epub(&bytes, title).expect("read_epub");

    let mut total_blocks = 0usize;
    let mut total_runs = 0usize;
    let mut max_runs_in_block = 0usize;
    let mut total_chars = 0usize;
    let mut max_chars_in_block = 0usize;
    let mut kind_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut table_blocks = 0usize;
    let mut image_blocks = 0usize;

    for page in &doc.pages {
        for block in &page.blocks {
            total_blocks += 1;
            *kind_counts.entry(format!("{:?}", block.block_kind)).or_insert(0) += 1;
            if block.table_rows.is_some() { table_blocks += 1; }
            if matches!(block.block_kind, scanmaster_core::BlockType::Image) { image_blocks += 1; }
            let runs = block.runs.len();
            total_runs += runs;
            max_runs_in_block = max_runs_in_block.max(runs);
            let chars: usize = block.runs.iter().map(|r| r.text.chars().count()).sum();
            total_chars += chars;
            max_chars_in_block = max_chars_in_block.max(chars);
        }
    }

    println!("pages: {}", doc.pages.len());
    println!("blocks: {total_blocks}");
    println!("runs: {total_runs} (avg {:.2}/block, max {max_runs_in_block} in one block)", total_runs as f64 / total_blocks as f64);
    println!("chars: {total_chars} (avg {:.1}/block, max {max_chars_in_block} in one block)", total_chars as f64 / total_blocks as f64);
    println!("table blocks: {table_blocks}, image blocks: {image_blocks}");
    println!("image_data entries: {}", doc.image_data.len());
    let mut kinds: Vec<_> = kind_counts.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1));
    for (k, c) in kinds {
        println!("  {k}: {c}");
    }
}
