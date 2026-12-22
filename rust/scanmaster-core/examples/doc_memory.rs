//! Memory a large document takes inside Scan Master (bytes allocated, counted exactly).
//! `cargo run --release -p scanmaster-core --example doc_memory -- 500500`
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let now = LIVE.fetch_add(l.size(), Ordering::Relaxed) + l.size();
        PEAK.fetch_max(now, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { LIVE.fetch_sub(l.size(), Ordering::Relaxed); System.dealloc(p, l) }
}
#[global_allocator]
static A: Counting = Counting;
fn mb() -> f64 { LIVE.load(Ordering::Relaxed) as f64 / 1048576.0 }
fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(500500);
    let mut html = String::from("<html><head><title>Big</title></head><body>");
    for i in 1..=n { html.push_str(&format!("<p>x {i}</p>\n")); }
    html.push_str("</body></html>");
    println!("html text: {:.0} MB", mb());
    let base = mb();
    let mut doc = scanmaster_core::html::import_html(&html, "Big");
    println!("after import: {:.0} MB", mb() - base);
    if std::env::args().nth(2).as_deref() == Some("compact") { doc.compact(); }
    println!("after import: {:.0} MB (peak {:.0} MB); document itself {:.0} MB", mb(), PEAK.load(Ordering::Relaxed) as f64 / 1048576.0, mb() - base);
    let blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
    println!("blocks: {blocks}; size_of Block {} Run {}", std::mem::size_of::<scanmaster_core::Block>(), std::mem::size_of::<scanmaster_core::Run>());
    let b = mb();
    let copy = doc.clone();
    println!("one clone costs {:.0} MB", mb() - b);
    drop(copy);
}
