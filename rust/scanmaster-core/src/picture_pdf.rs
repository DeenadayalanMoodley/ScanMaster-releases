//! A PDF of the scanned page pictures only: one page for each, at the size of the paper. A JPEG
//! goes in as it is (not compressed again); other pictures are stored without loss.

use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document as Pdf, Object, Stream};

use crate::dom::{Document, Page};

/// A4's long side, in points.
const A4_LONG: f32 = 842.0;

/// The PDF, and how many of the document's pages have no scanned picture (and so are not in it).
pub fn export_picture_pdf(doc: &Document) -> Result<(Vec<u8>, usize), String> {
    let mut pdf = Pdf::with_version("1.5");
    let pages_id = pdf.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    let mut without = 0;
    for page in &doc.pages {
        let Some(bytes) = page.image_path.as_ref().and_then(|k| doc.image_data.get(k)) else {
            without += 1;
            continue;
        };
        let number = kids.len() + 1;
        let (image, pixels) = image_stream(bytes).map_err(|e| format!("The picture of page {number} could not be read: {e}"))?;
        let ((pw, ph), (x, y, w, h)) = placement(bytes, pixels, page);
        let image_id = pdf.add_object(image);
        let number_of = |v: f32| Object::Real(v);
        let content = Content {
            operations: vec![
                Operation::new("q", vec![]),
                Operation::new("cm", vec![number_of(w), number_of(0.0), number_of(0.0), number_of(h), number_of(x), number_of(y)]),
                Operation::new("Do", vec![Object::Name(b"Im0".to_vec())]),
                Operation::new("Q", vec![]),
            ],
        };
        let content_id = pdf.add_object(Stream::new(dictionary! {}, content.encode().map_err(|e| e.to_string())?));
        let page_id = pdf.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![number_of(0.0), number_of(0.0), number_of(pw), number_of(ph)],
            "Contents" => content_id,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image_id } },
        });
        kids.push(page_id.into());
    }
    if kids.is_empty() {
        return Err("This document has no scanned page pictures.".into());
    }
    let count = kids.len() as i64;
    pdf.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }));
    let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    pdf.trailer.set("Root", catalog);
    let mut out = Vec::new();
    pdf.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok((out, without))
}

/// Width, height and number of colour components from a JPEG's frame header.
fn jpeg_frame(bytes: &[u8]) -> Option<(u32, u32, u8)> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
        // Baseline, extended and progressive frames: the kinds a PDF reader takes.
        if matches!(marker, 0xC0..=0xC2) {
            let f = bytes.get(i + 4..i + 10)?;
            return Some((u32::from(u16::from_be_bytes([f[3], f[4]])), u32::from(u16::from_be_bytes([f[1], f[2]])), f[5]));
        }
        i += 2 + length;
    }
    None
}

fn image_stream(bytes: &[u8]) -> Result<(Stream, (u32, u32)), String> {
    let dictionary = |w: u32, h: u32, space: &str| {
        dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(w), "Height" => i64::from(h), "ColorSpace" => space, "BitsPerComponent" => 8 }
    };
    if let Some((w, h, components @ (1 | 3))) = jpeg_frame(bytes) {
        let mut d = dictionary(w, h, if components == 1 { "DeviceGray" } else { "DeviceRGB" });
        d.set("Filter", "DCTDecode");
        let mut stream = Stream::new(d, bytes.to_vec());
        stream.allows_compression = false;
        return Ok((stream, (w, h)));
    }
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let (w, h) = (img.width(), img.height());
    let (space, data) = if matches!(img.color(), image::ColorType::L8 | image::ColorType::L16) {
        ("DeviceGray", img.to_luma8().into_raw())
    } else {
        // Transparency is put on white paper.
        let mut rgba = img.to_rgba8();
        for p in rgba.pixels_mut() {
            let a = u32::from(p[3]);
            for c in 0..3 {
                p[c] = ((u32::from(p[c]) * a + 255 * (255 - a)) / 255) as u8;
            }
        }
        ("DeviceRGB", image::DynamicImage::ImageRgba8(rgba).to_rgb8().into_raw())
    };
    let mut stream = Stream::new(dictionary(w, h, space), data);
    stream.compress().map_err(|e| e.to_string())?;
    Ok((stream, (w, h)))
}

/// Dots per inch as the file records it (JPEG JFIF or PNG pHYs), if it is a believable scan.
fn dpi(bytes: &[u8]) -> Option<(f32, f32)> {
    let be16 = |b: &[u8]| f32::from(u16::from_be_bytes([b[0], b[1]]));
    let found = if bytes.starts_with(&[0xFF, 0xD8]) && bytes.get(6..11) == Some(b"JFIF\0") {
        let d = bytes.get(13..18)?;
        match d[0] {
            1 => Some((be16(&d[1..3]), be16(&d[3..5]))),
            2 => Some((be16(&d[1..3]) * 2.54, be16(&d[3..5]) * 2.54)),
            _ => None,
        }
    } else if bytes.starts_with(b"\x89PNG") {
        let at = bytes.windows(4).take(4096).position(|w| w == b"pHYs")?;
        let d = bytes.get(at + 4..at + 13)?;
        let per_metre = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f32 * 0.0254;
        (d[8] == 1).then(|| (per_metre(&d[0..4]), per_metre(&d[4..8])))
    } else {
        None
    };
    // 72 and 96 are what programs write when they do not know.
    found.filter(|(x, y)| (100.0..=2400.0).contains(x) && (100.0..=2400.0).contains(y))
}

/// The page size in points, and where the picture goes on it (x, y, width, height).
fn placement(bytes: &[u8], (w, h): (u32, u32), page: &Page) -> ((f32, f32), (f32, f32, f32, f32)) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    if let Some((x, y)) = dpi(bytes) {
        let size = (w / x * 72.0, h / y * 72.0);
        return (size, (0.0, 0.0, size.0, size.1));
    }
    if let Some(layout) = page.layout.as_ref().filter(|l| l.width > 0 && l.height > 0) {
        let (mut pw, mut ph) = (layout.width as f32 / 20.0, layout.height as f32 / 20.0);
        if (w > h) != (pw > ph) {
            std::mem::swap(&mut pw, &mut ph);
        }
        let scale = (pw / w).min(ph / h);
        let (iw, ih) = (w * scale, h * scale);
        return ((pw, ph), ((pw - iw) / 2.0, (ph - ih) / 2.0, iw, ih));
    }
    let scale = A4_LONG / w.max(h);
    let size = (w * scale, h * scale);
    (size, (0.0, 0.0, size.0, size.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(400, 200, |x, y| image::Rgb([x as u8, y as u8, 7])));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn one_page_per_scan_and_a_jpeg_is_not_compressed_again() {
        let jpeg = encoded(image::ImageFormat::Jpeg);
        let mut doc = Document::default();
        doc.pages.clear();
        for (n, format) in [image::ImageFormat::Jpeg, image::ImageFormat::Png].into_iter().enumerate() {
            let key = format!("page{n}");
            doc.image_data.insert(key.clone(), if n == 0 { jpeg.clone() } else { encoded(format) });
            doc.pages.push(Page { image_path: Some(key), ..Default::default() });
        }
        doc.pages.push(Page::default());
        let (bytes, without) = export_picture_pdf(&doc).unwrap();
        assert_eq!(without, 1);
        assert!(bytes.windows(jpeg.len()).any(|w| w == jpeg), "the JPEG bytes are in the file as they were");
        assert_eq!(Pdf::load_mem(&bytes).unwrap().get_pages().len(), 2);
    }

    #[test]
    fn a_document_with_no_scans_is_an_error() {
        assert!(export_picture_pdf(&Document::default()).is_err());
    }

    #[test]
    fn the_recorded_resolution_sets_the_paper_size() {
        let mut jpeg = encoded(image::ImageFormat::Jpeg);
        jpeg[13] = 1;
        jpeg[14..18].copy_from_slice(&[0, 200, 0, 200]);
        let (size, _) = placement(&jpeg, (400, 200), &Page::default());
        assert_eq!(size, (144.0, 72.0));
    }
}
