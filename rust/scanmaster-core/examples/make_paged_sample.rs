//! Writes a ScanMaster document whose pages each have a page image (like a
//! scanned book), for testing the page viewer.
//!
//! cargo run -p scanmaster-core --release --example make_paged_sample -- out.smdx [pages]

use scanmaster_core::{Block, BlockType, Document, DocumentMetadata, Page, Run};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: make_paged_sample out.smdx [pages]");
    let count: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(4);
    let mut doc = Document { metadata: DocumentMetadata { title: "Paged sample".into(), lang: "en".into(), ..Default::default() }, ..Default::default() };
    for n in 1..=count {
        // A tall page picture with a coloured band and a block per page number.
        let shade = [(200u8, 60u8, 60u8), (60, 160, 60), (60, 90, 200), (190, 150, 40)][(n - 1) % 4];
        let img = image::RgbImage::from_fn(850, 1100, |x, y| {
            let band = y < 120;
            let digit_block = (80..80 + 60 * n as u32).contains(&x) && (300..500).contains(&y);
            if band || digit_block { image::Rgb([shade.0, shade.1, shade.2]) } else { image::Rgb([250, 250, 245]) }
        });
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let key = format!("images/page{n}.png");
        doc.image_data.insert(key.clone(), png);
        doc.pages.push(Page {
            number: n as i32,
            image_path: Some(key),
            blocks: vec![Block { block_kind: BlockType::Paragraph, style: "Normal".into(), alignment: "left".into(), runs: vec![Run { text: format!("Text of page {n}."), ..Default::default() }], ..Default::default() }],
            ..Default::default()
        });
    }
    std::fs::write(&out, scanmaster_core::smdx::write_smdx(&doc).unwrap()).unwrap();
    println!("wrote {out} with {count} pages");
}
