//! Scan clean-up: the 13 page corrections of Preferences > Scanning (split
//! facing pages, orientation, deskew, straighten lines, resolution, page
//! edges, white background, noise, motion blur, trapezoid, inverted colours,
//! black and white, colour marks). A port of the C# app's
//! `ImageProcessor.cs` (OpenCV) to `image` + `imageproc`, in the same order -
//! but applied: in C# the options were saved and never used. Differences:
//! orientation uses Tesseract's orientation detection (so upside-down and
//! anticlockwise pages are caught too), deskew searches the angle with a
//! projection profile, and resolution is really resampled to 300 dpi (C#
//! left it as a no-op).

use image::{imageops, DynamicImage, GrayImage, Luma, Rgb, RgbImage};
use imageproc::geometric_transformations::{Interpolation, Projection};

const WHITE: Rgb<u8> = Rgb([255, 255, 255]);

/// (setting key, label in Preferences) - the C# keys, so settings carry over.
/// The access keys are unique on the Scanning page.
pub(crate) const OPTIONS: [(&str, &str); 13] = [
    ("prefs.scan_split_facing", "Split &facing pages"),
    ("prefs.scan_correct_orient", "Correct p&age orientation"),
    ("prefs.scan_deskew", "Des&kew images"),
    ("prefs.scan_straighten_lines", "Straig&hten text lines"),
    ("prefs.scan_correct_res", "Correct image resol&ution"),
    ("prefs.scan_detect_edges", "Detect page edge&s"),
    ("prefs.scan_whiten_bg", "&Whiten background"),
    ("prefs.scan_reduce_noise", "Reduce ISO &noise"),
    ("prefs.scan_remove_blur", "Remove motion b&lur"),
    ("prefs.scan_correct_trapezoid", "Correct trape&zoid distortions"),
    ("prefs.scan_fix_inverted", "Fi&x inverted colors"),
    ("prefs.scan_convert_bw", "Conve&rt to black and white"),
    ("prefs.scan_remove_color_marks", "R&emove color marks"),
];

/// Which corrections are on (indices as in `OPTIONS`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScanProcessing {
    pub on: [bool; 13],
}

impl ScanProcessing {
    pub(crate) fn load() -> Self {
        let mut p = Self::default();
        if let Some(db) = crate::preferences_db_for_dialogs() {
            for (i, (key, _)) in OPTIONS.iter().enumerate() {
                p.on[i] = db.get_setting_bool(key, false);
            }
        }
        p
    }

    pub(crate) fn any(&self) -> bool {
        self.on.iter().any(|b| *b)
    }

    /// Cleans up one scanned page (any image format); returns one PNG, or
    /// two when facing pages were split. `dpi` is the scan resolution
    /// (None for a photo: it's estimated from an A4 page width).
    pub(crate) fn process(&self, bytes: &[u8], dpi: Option<u32>) -> Result<Vec<Vec<u8>>, String> {
        let source = image::load_from_memory(bytes).map_err(|e| format!("the scanned image could not be read: {e}"))?.to_rgb8();
        let pages = if self.on[0] { split_facing_pages(&source) } else { vec![source] };
        let mut out = Vec::new();
        for page in pages {
            let mut img = page;
            let mut gray_out = false;
            if self.on[10] {
                img = fix_inverted_colors(&img);
            }
            if self.on[1] {
                img = correct_orientation(&img);
            }
            if self.on[5] {
                img = detect_page_edges(&img);
            }
            if self.on[9] {
                img = correct_trapezoid(&img);
            }
            if self.on[2] {
                img = deskew(&img);
            }
            if self.on[3] {
                img = straighten_lines(&img);
            }
            if self.on[4] {
                img = correct_resolution(&img, dpi);
            }
            if self.on[6] {
                img = whiten_background(&img);
            }
            if self.on[7] {
                img = imageproc::filter::median_filter(&img, 1, 1);
            }
            if self.on[8] {
                img = remove_motion_blur(&img);
            }
            if self.on[12] {
                img = remove_color_marks(&img);
                gray_out = true;
            }
            if self.on[11] {
                img = convert_to_black_and_white(&img);
                gray_out = true;
            }
            let dynamic = if gray_out { DynamicImage::ImageLuma8(imageops::grayscale(&img)) } else { DynamicImage::ImageRgb8(img) };
            let mut png = Vec::new();
            dynamic.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
            out.push(png);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn gray(img: &RgbImage) -> GrayImage {
    imageops::grayscale(img)
}

/// Ink (dark) pixels as 255, by Otsu's threshold.
fn ink_mask(g: &GrayImage) -> GrayImage {
    let level = imageproc::contrast::otsu_level(g);
    GrayImage::from_fn(g.width(), g.height(), |x, y| if g.get_pixel(x, y)[0] <= level { Luma([255]) } else { Luma([0]) })
}

/// Outer contours (point lists) of a binary image.
fn outer_contours(binary: &GrayImage) -> Vec<Vec<imageproc::point::Point<i32>>> {
    imageproc::contours::find_contours::<i32>(binary).into_iter().filter(|c| c.parent.is_none()).map(|c| c.points).collect()
}

fn polygon_area(points: &[imageproc::point::Point<i32>]) -> f64 {
    let n = points.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let (a, b) = (points[i], points[(i + 1) % n]);
        sum += a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64;
    }
    sum.abs() / 2.0
}

fn bounding_box(points: &[imageproc::point::Point<i32>]) -> (i32, i32, i32, i32) {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for p in points {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
}

/// Edges of the page: blurred, Canny, closed with two 3x3 dilations.
fn edge_map(img: &RgbImage) -> GrayImage {
    let blurred = imageproc::filter::gaussian_blur_f32(&gray(img), 1.1);
    let edges = imageproc::edges::canny(&blurred, 50.0, 150.0);
    let once = imageproc::morphology::dilate(&edges, imageproc::distance_transform::Norm::LInf, 1);
    imageproc::morphology::dilate(&once, imageproc::distance_transform::Norm::LInf, 1)
}

/// A smaller copy (longest side `max_side`) and the factor it was shrunk by.
fn shrink(img: &RgbImage, max_side: u32) -> (RgbImage, f32) {
    let longest = img.width().max(img.height());
    if longest <= max_side {
        return (img.clone(), 1.0);
    }
    let f = max_side as f32 / longest as f32;
    let small = imageops::resize(img, ((img.width() as f32 * f) as u32).max(1), ((img.height() as f32 * f) as u32).max(1), imageops::FilterType::Triangle);
    (small, f)
}

// ---------------------------------------------------------------------------
// The corrections
// ---------------------------------------------------------------------------

/// A landscape image (a book spread) becomes its left and right halves.
fn split_facing_pages(img: &RgbImage) -> Vec<RgbImage> {
    if img.width() <= img.height() {
        return vec![img.clone()];
    }
    let half = img.width() / 2;
    vec![
        imageops::crop_imm(img, 0, 0, half, img.height()).to_image(),
        imageops::crop_imm(img, half, 0, img.width() - half, img.height()).to_image(),
    ]
}

/// White text on a dark background (mean brightness below half) is turned
/// into dark text on white.
fn fix_inverted_colors(img: &RgbImage) -> RgbImage {
    let g = gray(img);
    let mean = g.pixels().map(|p| p[0] as u64).sum::<u64>() as f64 / (g.width() as f64 * g.height() as f64).max(1.0);
    if mean < 128.0 {
        let mut out = img.clone();
        imageops::invert(&mut out);
        out
    } else {
        img.clone()
    }
}

/// Turns a page whose text runs sideways or upside down. Tesseract's
/// orientation detection decides (90/180/270); without it, a page whose
/// ink lines run vertically is turned 90 degrees clockwise, as in C#.
fn correct_orientation(img: &RgbImage) -> RgbImage {
    match find_turn(img) {
        Some(90) => imageops::rotate90(img),
        Some(180) => imageops::rotate180(img),
        Some(270) => imageops::rotate270(img),
        _ => img.clone(),
    }
}

/// How far (90, 180 or 270 degrees clockwise) a page must be turned to read upright; None if it already does.
///
/// Tesseract's orientation detection decides when it is sure. A page with little text (a list, a short page)
/// gets a right answer it is not sure of, so then the page is read both ways up and the way that reads better
/// wins (a page on its side: both ways round are tried). With no orientation answer at all, the page is read
/// the right way up and upside down.
pub(crate) fn find_turn(img: &RgbImage) -> Option<u32> {
    let (small, _) = shrink(img, 1600);
    let png = |i: &RgbImage| {
        let mut png = Vec::new();
        DynamicImage::ImageRgb8(i.clone()).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok().map(|_| png)
    };
    let original = png(&small)?;
    let quality_turned = |turn: u32| {
        let turned = match turn {
            90 => imageops::rotate90(&small),
            180 => imageops::rotate180(&small),
            _ => imageops::rotate270(&small),
        };
        png(&turned).map_or(0.0, |p| crate::ocr_tesseract::reading_quality(&p, "eng"))
    };
    match crate::ocr_tesseract::detect_orientation(&original) {
        Some((turn @ (90 | 180 | 270), confidence)) if confidence >= 2.0 => return Some(turn),
        Some((180, confidence)) if confidence >= 0.1 => {
            // Upside down, but not sure: does it read better turned round?
            let before = crate::ocr_tesseract::reading_quality(&original, "eng");
            if quality_turned(180) > before * 1.3 + 3.0 {
                return Some(180);
            }
        }
        Some((90 | 270, confidence)) if confidence >= 0.1 => {
            // On its side, but not sure which way round it should go: the way that reads, wins.
            let (cw, ccw) = (quality_turned(90), quality_turned(270));
            let (best, turn) = if cw >= ccw { (cw, 90) } else { (ccw, 270) };
            if best >= 5.0 && best > 2.0 * cw.min(ccw) {
                return Some(turn);
            }
        }
        Some((0, _)) => {}
        // No answer: is it upside down?
        _ if crate::ocr_tesseract::is_available() => {
            let before = crate::ocr_tesseract::reading_quality(&original, "eng");
            if quality_turned(180) > before * 1.3 + 3.0 {
                return Some(180);
            }
        }
        _ => {}
    }
    text_runs_vertically(&gray(&small)).then_some(90)
}

/// A picture turned so its text reads upright, as JPEG, and how far it was turned (90, 180 or 270 degrees
/// clockwise); None when it already reads upright (or the way it runs cannot be told).
pub(crate) fn turn_upright(bytes: &[u8]) -> Result<Option<(Vec<u8>, u32)>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("the picture could not be read: {e}"))?.to_rgb8();
    let Some(turn) = find_turn(&img) else { return Ok(None) };
    let turned = match turn {
        90 => imageops::rotate90(&img),
        180 => imageops::rotate180(&img),
        _ => imageops::rotate270(&img),
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&turned).map_err(|e| e.to_string())?;
    Ok(Some((jpeg, turn)))
}

/// Text lines make the row profile of the ink spiky; sideways text makes
/// the column profile spiky instead.
fn text_runs_vertically(g: &GrayImage) -> bool {
    let ink = ink_mask(g);
    let (w, h) = (ink.width() as usize, ink.height() as usize);
    let mut rows = vec![0f64; h];
    let mut cols = vec![0f64; w];
    let mut total = 0f64;
    for (x, y, p) in ink.enumerate_pixels() {
        if p[0] > 0 {
            rows[y as usize] += 1.0;
            cols[x as usize] += 1.0;
            total += 1.0;
        }
    }
    // Too little (or too much) ink to tell.
    if total < (w * h) as f64 * 0.005 || total > (w * h) as f64 * 0.5 {
        return false;
    }
    let spread = |v: &[f64]| {
        let n = v.len().max(1) as f64;
        let mean = v.iter().sum::<f64>() / n;
        v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n / (mean * mean).max(1e-9)
    };
    spread(&cols) > spread(&rows) * 2.0
}

/// The skew angle in degrees (positive = the text runs down to the right),
/// by the angle whose ink row profile is sharpest; None when level.
fn skew_angle(img: &RgbImage) -> Option<f32> {
    let (small, _) = shrink(img, 1400);
    let ink = ink_mask(&gray(&small));
    let mut points: Vec<(f32, f32)> = ink.enumerate_pixels().filter(|(_, _, p)| p[0] > 0).map(|(x, y, _)| (x as f32, y as f32)).collect();
    let (w, h) = (ink.width() as f32, ink.height() as f32);
    if points.len() < 200 || points.len() as f32 > w * h * 0.5 {
        return None;
    }
    if points.len() > 60_000 {
        let step = points.len() / 60_000 + 1;
        points = points.into_iter().step_by(step).collect();
    }
    let bins = (w + h) as usize * 2 + 4;
    let offset = w + h;
    let score = |deg: f32| -> f64 {
        let (s, c) = deg.to_radians().sin_cos();
        let mut hist = vec![0u32; bins];
        for &(x, y) in &points {
            let b = (y * c - x * s + offset) as usize;
            if b < bins {
                hist[b] += 1;
            }
        }
        hist.iter().map(|&n| (n as f64) * (n as f64)).sum()
    };
    let mut best = (0.0f32, score(0.0));
    let mut a = -10.0f32;
    while a <= 10.0 {
        let s = score(a);
        if s > best.1 {
            best = (a, s);
        }
        a += 0.2;
    }
    let mut a = best.0 - 0.2;
    let end = best.0 + 0.2;
    while a <= end {
        let s = score(a);
        if s > best.1 {
            best = (a, s);
        }
        a += 0.02;
    }
    (best.0.abs() >= 0.1).then_some(best.0)
}

/// Rotates a skewed page level, growing the canvas (white) so no corner is
/// cut off, as C# did.
fn deskew(img: &RgbImage) -> RgbImage {
    match skew_angle(img) {
        Some(angle) => imageproc::geometric_transformations::rotate_about_center_no_crop(img, -angle.to_radians(), Interpolation::Bilinear, WHITE),
        None => img.clone(),
    }
}

/// Bends wavy text lines (book spine curvature) straight: each line's ink
/// centre is found every 1/20 of its width and that strip is shifted to the
/// line's average height (the C# method).
fn straighten_lines(img: &RgbImage) -> RgbImage {
    let ink = ink_mask(&gray(img));
    let (w, h) = (ink.width() as usize, ink.height() as usize);
    // Dilate horizontally by width/4 to join a line's words.
    let k = (w / 8).max(1);
    let mut joined = GrayImage::new(w as u32, h as u32);
    for y in 0..h {
        let mut prefix = vec![0u32; w + 1];
        for x in 0..w {
            prefix[x + 1] = prefix[x] + u32::from(ink.get_pixel(x as u32, y as u32)[0] > 0);
        }
        for x in 0..w {
            let (a, b) = (x.saturating_sub(k), (x + k + 1).min(w));
            if prefix[b] > prefix[a] {
                joined.put_pixel(x as u32, y as u32, Luma([255]));
            }
        }
    }
    let lines = outer_contours(&joined);
    if lines.len() < 2 {
        return img.clone();
    }
    let mut out = img.clone();
    for contour in lines {
        let (bx, by, bw, bh) = bounding_box(&contour);
        if bh < 5 || (bw as usize) < w / 3 {
            continue;
        }
        let step = (bw / 20).max(1);
        let mut centres = Vec::new();
        let mut x = bx;
        while x < bx + bw {
            let (mut sum, mut count) = (0i64, 0i64);
            for y in by..by + bh {
                if ink.get_pixel(x as u32, y as u32)[0] > 0 {
                    sum += y as i64;
                    count += 1;
                }
            }
            if count > 0 {
                centres.push((x, (sum / count) as i32));
            }
            x += step;
        }
        if centres.len() < 3 {
            continue;
        }
        let avg = centres.iter().map(|c| c.1 as f64).sum::<f64>() / centres.len() as f64;
        for (px, py) in centres {
            let shift = (avg - py as f64) as i32;
            if shift.abs() < 2 {
                continue;
            }
            let x0 = (px - step / 2).max(0);
            let x1 = (px + step / 2).min(w as i32);
            for x in x0..x1 {
                for y in by..by + bh {
                    let src = y - shift;
                    if src >= 0 && (src as usize) < h {
                        out.put_pixel(x as u32, y as u32, *img.get_pixel(x as u32, src as u32));
                    }
                }
            }
        }
    }
    out
}

/// Resamples to 300 dpi, the resolution OCR reads best, when the page is
/// well below 250 or above 400 dpi. A photo's dpi is estimated as if the
/// page were A4 wide (8.27 in).
fn correct_resolution(img: &RgbImage, dpi: Option<u32>) -> RgbImage {
    let dpi = dpi.filter(|d| *d > 0).map(|d| d as f32).unwrap_or(img.width() as f32 / 8.27);
    if (250.0..=400.0).contains(&dpi) {
        return img.clone();
    }
    let f = (300.0 / dpi).clamp(0.25, 4.0);
    let (w, h) = (((img.width() as f32 * f) as u32).clamp(1, 12_000), ((img.height() as f32 * f) as u32).clamp(1, 12_000));
    imageops::resize(img, w, h, imageops::FilterType::CatmullRom)
}

/// Crops away what's around the page (scanner lid, table): the largest
/// outline covering at least a tenth of the image, plus a 5-pixel margin.
fn detect_page_edges(img: &RgbImage) -> RgbImage {
    let image_area = img.width() as f64 * img.height() as f64;
    let Some(page) = outer_contours(&edge_map(img))
        .into_iter()
        .map(|c| (polygon_area(&c), c))
        .filter(|(a, _)| *a > image_area * 0.1)
        .max_by(|a, b| a.0.total_cmp(&b.0))
    else {
        return img.clone();
    };
    let (x, y, w, h) = bounding_box(&page.1);
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    if x > 5 || y > 5 || x + w < iw - 5 || y + h < ih - 5 {
        let m = 5;
        let x0 = (x - m).max(0);
        let y0 = (y - m).max(0);
        let cw = (w + 2 * m).min(iw - x0);
        let ch = (h + 2 * m).min(ih - y0);
        return imageops::crop_imm(img, x0 as u32, y0 as u32, cw.max(1) as u32, ch.max(1) as u32).to_image();
    }
    img.clone()
}

/// Flattens a page photographed at an angle: the page's four corners are
/// found and pulled out to a rectangle.
fn correct_trapezoid(img: &RgbImage) -> RgbImage {
    let image_area = img.width() as f64 * img.height() as f64;
    let Some((_, page)) = outer_contours(&edge_map(img))
        .into_iter()
        .map(|c| (polygon_area(&c), c))
        .filter(|(a, _)| *a > image_area * 0.15)
        .max_by(|a, b| a.0.total_cmp(&b.0))
    else {
        return img.clone();
    };
    let perimeter = imageproc::geometry::arc_length(&page, true);
    let corners = imageproc::geometry::approximate_polygon_dp(&page, 0.02 * perimeter, true);
    if corners.len() != 4 {
        return img.clone();
    }
    // Top-left, top-right, bottom-right, bottom-left.
    let mut sorted: Vec<(f32, f32)> = corners.iter().map(|p| (p.x as f32, p.y as f32)).collect();
    sorted.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
    let (mut top, mut bottom) = (vec![sorted[0], sorted[1]], vec![sorted[2], sorted[3]]);
    top.sort_by(|a, b| a.0.total_cmp(&b.0));
    bottom.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ordered = [top[0], top[1], bottom[1], bottom[0]];
    let dist = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let w = dist(ordered[0], ordered[1]).max(dist(ordered[3], ordered[2]));
    let h = dist(ordered[0], ordered[3]).max(dist(ordered[1], ordered[2]));
    if w < 100.0 || h < 100.0 {
        return img.clone();
    }
    let target = [(0.0, 0.0), (w - 1.0, 0.0), (w - 1.0, h - 1.0), (0.0, h - 1.0)];
    let Some(projection) = Projection::from_control_points(ordered, target) else { return img.clone() };
    let mut out = RgbImage::from_pixel(w as u32, h as u32, WHITE);
    imageproc::geometric_transformations::warp_into(img, &projection, Interpolation::Bilinear, WHITE, &mut out);
    out
}

/// Turns the paper white: a pixel not darker than its 51x51 neighbourhood
/// (by more than 10) is background (C#'s adaptive threshold, mean-based).
fn whiten_background(img: &RgbImage) -> RgbImage {
    whiten_background_with(img, 25)
}

/// `whiten_background` with a neighbourhood of `r` pixels each way.
fn whiten_background_with(img: &RgbImage, r: usize) -> RgbImage {
    let g = gray(img);
    let (w, h) = (g.width() as usize, g.height() as usize);
    // Integral image with a zero first row and column.
    let mut sum = vec![0u64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0u64;
        for x in 0..w {
            row += g.get_pixel(x as u32, y as u32)[0] as u64;
            sum[(y + 1) * (w + 1) + x + 1] = sum[y * (w + 1) + x + 1] + row;
        }
    }
    let mut out = img.clone();
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(w));
            let total = sum[y1 * (w + 1) + x1] + sum[y0 * (w + 1) + x0] - sum[y0 * (w + 1) + x1] - sum[y1 * (w + 1) + x0];
            let mean = total as f64 / ((x1 - x0) * (y1 - y0)) as f64;
            if g.get_pixel(x as u32, y as u32)[0] as f64 > mean - 10.0 {
                out.put_pixel(x as u32, y as u32, WHITE);
            }
        }
    }
    out
}

/// Sharpens against the direction of the blur (from the gradients), or
/// all round when there's no clear direction (the C# kernels).
fn remove_motion_blur(img: &RgbImage) -> RgbImage {
    let g = gray(img);
    let gx: f64 = imageproc::gradients::horizontal_sobel(&g).pixels().map(|p| (p[0] as f64).abs()).sum();
    let gy: f64 = imageproc::gradients::vertical_sobel(&g).pixels().map(|p| (p[0] as f64).abs()).sum();
    let kernel: [f32; 9] = if gx > gy * 1.3 {
        [0.0, -1.0, 0.0, 0.0, 3.0, 0.0, 0.0, -1.0, 0.0]
    } else if gy > gx * 1.3 {
        [0.0, 0.0, 0.0, -1.0, 3.0, -1.0, 0.0, 0.0, 0.0]
    } else {
        [0.0, -1.0, 0.0, -1.0, 5.0, -1.0, 0.0, -1.0, 0.0]
    };
    imageproc::filter::filter_clamped(img, imageproc::kernel::Kernel::new(&kernel, 3, 3))
}

/// Coloured marks (stamps, highlighter, coloured pen) become white; the
/// rest becomes greyscale, keeping black text.
fn remove_color_marks(img: &RgbImage) -> RgbImage {
    let mut mask = GrayImage::from_fn(img.width(), img.height(), |x, y| {
        let Rgb([r, g, b]) = *img.get_pixel(x, y);
        let max = r.max(g).max(b) as f32;
        let min = r.min(g).min(b) as f32;
        let saturation = if max > 0.0 { (max - min) / max * 255.0 } else { 0.0 };
        if saturation > 60.0 && max > 80.0 { Luma([255]) } else { Luma([0]) }
    });
    mask = imageproc::morphology::dilate(&mask, imageproc::distance_transform::Norm::LInf, 1);
    let g = gray(img);
    RgbImage::from_fn(img.width(), img.height(), |x, y| {
        if mask.get_pixel(x, y)[0] > 0 {
            WHITE
        } else {
            let v = g.get_pixel(x, y)[0];
            Rgb([v, v, v])
        }
    })
}

/// Pure black and white by Otsu's threshold.
fn convert_to_black_and_white(img: &RgbImage) -> RgbImage {
    let g = gray(img);
    let level = imageproc::contrast::otsu_level(&g);
    RgbImage::from_fn(img.width(), img.height(), |x, y| if g.get_pixel(x, y)[0] > level { WHITE } else { Rgb([0, 0, 0]) })
}

// ---------------------------------------------------------------------------
// Page edges for a camera picture
// ---------------------------------------------------------------------------

/// The page in a photo, as its corners (top-left, top-right, bottom-right,
/// bottom-left, in image pixels): the page is found as the big bright area
/// against a darker desk or mat; failing that, as the biggest outline drawn
/// by the edges in the picture. None when no page-shaped outline is found.
pub(crate) fn find_page_corners(img: &RgbImage) -> Option<[(f32, f32); 4]> {
    let (small, f) = shrink(img, 640);
    let g = gray(&small);
    let (w, h) = (g.width() as f64, g.height() as f64);
    let edges = edge_map(&small);
    // 1. The bright region: paper against something darker.
    let level = imageproc::contrast::otsu_level(&g);
    let bright = GrayImage::from_fn(g.width(), g.height(), |x, y| if g.get_pixel(x, y)[0] > level { Luma([255]) } else { Luma([0]) });
    let bright = pad_mask(&bright);
    let bright = imageproc::morphology::close(&bright, imageproc::distance_transform::Norm::LInf, 4);
    let bright = imageproc::morphology::open(&bright, imageproc::distance_transform::Norm::LInf, 3);
    if let Some(q) = page_quad_of(&bright, w, h, None, &edges) {
        return Some(grow_quad(q, 0.015, w, h).map(|(x, y)| (x / f, y / f)));
    }
    // 2. The edges: the biggest outline that has paper inside it.
    let closed = imageproc::morphology::close(&pad_mask(&edges), imageproc::distance_transform::Norm::LInf, 3);
    page_quad_of(&closed, w, h, Some(&g), &edges).map(|q| grow_quad(q, 0.015, w, h).map(|(x, y)| (x / f, y / f)))
}

/// How much room `pad_mask` adds all round.
const PAD: u32 = 10;

/// A mask with room all round: the picture's own edge pixels carried outward (so a page that runs off the
/// picture goes on running), then a ring of nothing, which outline-following needs to see a region that
/// touches the edge of the picture as a closed shape.
fn pad_mask(mask: &GrayImage) -> GrayImage {
    let (w, h) = (mask.width(), mask.height());
    GrayImage::from_fn(w + 2 * PAD, h + 2 * PAD, |x, y| {
        if x == 0 || y == 0 || x == w + 2 * PAD - 1 || y == h + 2 * PAD - 1 {
            Luma([0])
        } else {
            let (sx, sy) = ((i64::from(x) - i64::from(PAD)).clamp(0, i64::from(w) - 1) as u32, (i64::from(y) - i64::from(PAD)).clamp(0, i64::from(h) - 1) as u32);
            *mask.get_pixel(sx, sy)
        }
    })
}

/// The corners pushed outward from the middle by `fraction` of the way to each, kept inside the picture.
fn grow_quad(q: [(f32, f32); 4], fraction: f32, w: f64, h: f64) -> [(f32, f32); 4] {
    let (cx, cy) = (q.iter().map(|p| p.0).sum::<f32>() / 4.0, q.iter().map(|p| p.1).sum::<f32>() / 4.0);
    q.map(|(x, y)| (
        (x + (x - cx) * fraction).clamp(0.0, w as f32 - 1.0),
        (y + (y - cy) * fraction).clamp(0.0, h as f32 - 1.0),
    ))
}

/// Whether there is writing (lots of edges) outside the outline: the outline then cut part of the page off.
fn content_outside(edges: &GrayImage, q: &[(f32, f32); 4]) -> bool {
    let (w, h) = (edges.width() as f64, edges.height() as f64);
    let wide = grow_quad(*q, 0.05, w, h);
    let inside = |quad: &[(f32, f32); 4], x: f32, y: f32| {
        let mut sign = 0.0f32;
        for i in 0..4 {
            let (a, b) = (quad[i], quad[(i + 1) % 4]);
            let cross = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
            if sign == 0.0 {
                sign = cross;
            } else if cross * sign < 0.0 {
                return false;
            }
        }
        true
    };
    let (mut in_edges, mut in_n, mut out_edges, mut out_n) = (0u64, 0u64, 0u64, 0u64);
    for y in (0..edges.height()).step_by(2) {
        for x in (0..edges.width()).step_by(2) {
            let edge = edges.get_pixel(x, y)[0] > 0;
            if inside(&wide, x as f32, y as f32) {
                in_n += 1;
                in_edges += u64::from(edge);
            } else {
                out_n += 1;
                out_edges += u64::from(edge);
            }
        }
    }
    if in_n == 0 || out_n < in_n / 10 || in_edges == 0 {
        return false;
    }
    // A desk with a pattern has edges too, but not nearly as many as the printed page.
    let (inside_density, outside_density) = (in_edges as f64 / in_n as f64, out_edges as f64 / out_n as f64);
    outside_density > 0.5 * inside_density && outside_density > 0.02
}

/// The biggest outline of `mask` that is a convex four-cornered shape of a sensible size, as ordered corners.
fn page_quad_of(mask: &GrayImage, w: f64, h: f64, check_inside: Option<&GrayImage>, edges: &GrayImage) -> Option<[(f32, f32); 4]> {
    // The mask is padded (see `pad_mask`): its outlines are back in the picture's own coordinates.
    let back = |p: imageproc::point::Point<i32>| {
        imageproc::point::Point::new((p.x - PAD as i32).clamp(0, w as i32 - 1), (p.y - PAD as i32).clamp(0, h as i32 - 1))
    };
    let mut outlines: Vec<(f64, Vec<imageproc::point::Point<i32>>)> = outer_contours(mask)
        .into_iter()
        .map(|c| c.into_iter().map(back).collect::<Vec<_>>())
        .map(|c| (polygon_area(&c), c))
        .filter(|(a, _)| *a >= w * h * 0.2)
        .collect();
    outlines.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, outline) in outlines.into_iter().take(3) {
        let hull = imageproc::geometry::convex_hull(outline);
        let perimeter = imageproc::geometry::arc_length(&hull, true);
        for epsilon in [0.015, 0.025, 0.04, 0.06] {
            let corners = imageproc::geometry::approximate_polygon_dp(&hull, epsilon * perimeter, true);
            if corners.len() != 4 {
                continue;
            }
            let quad = order_corners(&corners.iter().map(|p| (p.x as f32, p.y as f32)).collect::<Vec<_>>());
            if is_page_shaped(&quad, w, h) && check_inside.is_none_or(|g| paper_inside(g, &quad)) && !content_outside(edges, &quad) {
                return Some(quad);
            }
        }
        // Not simplified to four corners (an outline running along the edge of the picture can lose one):
        // the smallest rectangle round it, if the page fills it.
        if hull.len() >= 3 {
            let rect = imageproc::geometry::min_area_rect(&hull);
            let rect_area = polygon_area(&rect);
            if rect_area > 0.0 && polygon_area(&hull) / rect_area >= 0.85 {
                let quad = order_corners(&rect.iter().map(|p| (p.x as f32, p.y as f32)).collect::<Vec<_>>());
                if is_page_shaped(&quad, w, h) && check_inside.is_none_or(|g| paper_inside(g, &quad)) && !content_outside(edges, &quad) {
                    return Some(quad);
                }
            }
        }
    }
    None
}

/// The four corners in clockwise order (on the screen, y down), starting at the top-left-most one.
fn order_corners(points: &[(f32, f32)]) -> [(f32, f32); 4] {
    let n = points.len() as f32;
    let (cx, cy) = (points.iter().map(|p| p.0).sum::<f32>() / n, points.iter().map(|p| p.1).sum::<f32>() / n);
    let mut sorted = points.to_vec();
    // With y down, increasing angle goes clockwise.
    sorted.sort_by(|a, b| (a.1 - cy).atan2(a.0 - cx).total_cmp(&(b.1 - cy).atan2(b.0 - cx)));
    let start = (0..4).min_by(|&i, &j| (sorted[i].0 + sorted[i].1).total_cmp(&(sorted[j].0 + sorted[j].1))).unwrap_or(0);
    [sorted[start], sorted[(start + 1) % 4], sorted[(start + 2) % 4], sorted[(start + 3) % 4]]
}

fn is_page_shaped(q: &[(f32, f32); 4], w: f64, h: f64) -> bool {
    let dist = |a: (f32, f32), b: (f32, f32)| (((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)) as f64).sqrt();
    let sides = [dist(q[0], q[1]), dist(q[1], q[2]), dist(q[2], q[3]), dist(q[3], q[0])];
    if sides.iter().any(|s| *s < 0.15 * w.min(h)) {
        return false;
    }
    // Convex: every turn goes the same way.
    let mut sign = 0.0f32;
    for i in 0..4 {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        let cross = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        if sign == 0.0 {
            sign = cross;
        } else if cross * sign < 0.0 {
            return false;
        }
    }
    let area = {
        let pts: Vec<imageproc::point::Point<i32>> = q.iter().map(|p| imageproc::point::Point::new(p.0 as i32, p.1 as i32)).collect();
        polygon_area(&pts)
    };
    if area < 0.2 * w * h {
        return false;
    }
    // Page-like proportions, not a sliver.
    let (width, height) = (sides[0].max(sides[2]), sides[1].max(sides[3]));
    (0.35..=2.8).contains(&(width / height))
}

/// Whether the inside of the outline is brighter than what is outside it (paper on a desk), or covers nearly all the picture.
fn paper_inside(g: &GrayImage, q: &[(f32, f32); 4]) -> bool {
    let inside = |x: f32, y: f32| {
        let mut sign = 0.0f32;
        for i in 0..4 {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            let cross = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
            if sign == 0.0 {
                sign = cross;
            } else if cross * sign < 0.0 {
                return false;
            }
        }
        true
    };
    let (mut sum_in, mut n_in, mut sum_out, mut n_out) = (0u64, 0u64, 0u64, 0u64);
    for y in (0..g.height()).step_by(4) {
        for x in (0..g.width()).step_by(4) {
            let v = g.get_pixel(x, y)[0] as u64;
            if inside(x as f32, y as f32) {
                sum_in += v;
                n_in += 1;
            } else {
                sum_out += v;
                n_out += 1;
            }
        }
    }
    if n_in == 0 {
        return false;
    }
    if n_out < n_in / 20 {
        return true;
    }
    sum_in / n_in > sum_out / n_out.max(1) + 15
}

/// A camera picture cut to the page and straightened to a rectangle (a page
/// photographed at an angle, or turned on the desk, comes out upright and
/// square). Returns JPEG bytes, or None when no page was found: the picture is
/// then best used as it is.
pub(crate) fn crop_to_page(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("the picture could not be read: {e}"))?.to_rgb8();
    let Some(corners) = find_page_corners(&img) else { return Ok(None) };
    let dist = |a: (f32, f32), b: (f32, f32)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let w = dist(corners[0], corners[1]).max(dist(corners[3], corners[2])).clamp(1.0, 6000.0);
    let h = dist(corners[0], corners[3]).max(dist(corners[1], corners[2])).clamp(1.0, 6000.0);
    let target = [(0.0, 0.0), (w - 1.0, 0.0), (w - 1.0, h - 1.0), (0.0, h - 1.0)];
    let Some(projection) = Projection::from_control_points(corners, target) else { return Ok(None) };
    let mut out = RgbImage::from_pixel(w as u32, h as u32, WHITE);
    imageproc::geometric_transformations::warp_into(&img, &projection, Interpolation::Bilinear, WHITE, &mut out);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&out).map_err(|e| e.to_string())?;
    Ok(Some(jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white page with dark text-like lines, rotated by `degrees`
    /// (clockwise, as imageproc rotates).
    fn lined_page(degrees: f32) -> RgbImage {
        let mut img = RgbImage::from_pixel(900, 1200, WHITE);
        for line in 0..20 {
            let y = 100 + line * 50;
            for x in 100..800 {
                // Words: dark runs with gaps.
                if (x / 40) % 4 != 3 {
                    for dy in 0..12 {
                        img.put_pixel(x, y + dy, Rgb([20, 20, 20]));
                    }
                }
            }
        }
        if degrees == 0.0 {
            img
        } else {
            imageproc::geometric_transformations::rotate_about_center(&img, degrees.to_radians(), Interpolation::Bilinear, WHITE)
        }
    }

    #[test]
    fn deskew_finds_and_undoes_the_tilt() {
        for tilt in [3.0f32, -2.0] {
            let page = lined_page(tilt);
            let angle = skew_angle(&page).expect("a tilt");
            assert!((angle - tilt).abs() < 0.3, "tilt {tilt}: found {angle}");
            let level = deskew(&page);
            let after = skew_angle(&level).unwrap_or(0.0);
            assert!(after.abs() < 0.3, "tilt {tilt}: still {after} after deskew");
        }
        assert_eq!(skew_angle(&lined_page(0.0)), None);
    }

    #[test]
    fn facing_pages_split_and_inverted_pages_fixed() {
        let spread = RgbImage::from_pixel(1000, 600, WHITE);
        let halves = split_facing_pages(&spread);
        assert_eq!(halves.len(), 2);
        assert_eq!((halves[0].width(), halves[1].width()), (500, 500));
        assert_eq!(split_facing_pages(&RgbImage::new(600, 1000)).len(), 1);
        let dark = RgbImage::from_pixel(10, 10, Rgb([10, 10, 10]));
        assert_eq!(fix_inverted_colors(&dark).get_pixel(0, 0), &Rgb([245, 245, 245]));
    }

    #[test]
    fn sideways_text_is_detected() {
        let page = lined_page(0.0);
        assert!(!text_runs_vertically(&gray(&page)));
        assert!(text_runs_vertically(&gray(&imageops::rotate90(&page))));
    }

    #[test]
    fn page_edges_are_cropped_and_color_marks_removed() {
        // A white page on a dark scanner bed.
        let mut img = RgbImage::from_pixel(800, 1000, Rgb([40, 40, 40]));
        for y in 100..900 {
            for x in 100..700 {
                img.put_pixel(x, y, WHITE);
            }
        }
        let cropped = detect_page_edges(&img);
        assert!(cropped.width() < 700 && cropped.width() > 580, "width {}", cropped.width());
        assert!(cropped.height() < 900 && cropped.height() > 780, "height {}", cropped.height());

        let mut marked = RgbImage::from_pixel(50, 50, WHITE);
        marked.put_pixel(10, 10, Rgb([0, 0, 0]));
        for x in 30..40 {
            marked.put_pixel(x, 30, Rgb([250, 230, 20])); // yellow highlighter
        }
        let clean = remove_color_marks(&marked);
        assert_eq!(clean.get_pixel(10, 10), &Rgb([0, 0, 0]));
        assert_eq!(clean.get_pixel(35, 30), &WHITE);
    }

    /// A real page (SCANMASTER_SCAN_SAMPLE): orientation, page edges and
    /// deskew, then Tesseract reads it. Run with --ignored.
    #[test]
    #[ignore]
    fn real_scan_sample_is_turned_cropped_levelled_and_readable() {
        let Ok(path) = std::env::var("SCANMASTER_SCAN_SAMPLE") else { return };
        let bytes = std::fs::read(&path).unwrap();
        println!("orientation found: {:?}", crate::ocr_tesseract::detect_rotation(&bytes));
        let mut p = ScanProcessing::default();
        p.on[1] = true;
        p.on[5] = true;
        p.on[2] = true;
        let out = p.process(&bytes, Some(200)).unwrap();
        let result = image::load_from_memory(&out[0]).unwrap().to_rgb8();
        println!("result {}x{}, skew left: {:?}", result.width(), result.height(), skew_angle(&result));
        std::fs::write(format!("{path}.processed.png"), &out[0]).unwrap();
        let text = crate::ocr_tesseract::recognize(&out[0], "en").map(|r| r.text).unwrap_or_else(|e| e);
        println!("OCR: {}", text.chars().take(300).collect::<String>().replace('\n', " | "));
        let raw = crate::ocr_tesseract::recognize(&bytes, "en").map(|r| r.text).unwrap_or_else(|e| e);
        println!("OCR without clean-up: {}", raw.chars().take(200).collect::<String>().replace('\n', " | "));
    }

    #[test]
    fn processing_returns_pngs_and_two_pages_for_a_spread() {
        let mut p = ScanProcessing::default();
        p.on[0] = true; // split
        p.on[11] = true; // black and white
        let mut png = Vec::new();
        DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 200, Rgb([200, 200, 200]))).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let out = p.process(&png, Some(300)).unwrap();
        assert_eq!(out.len(), 2);
        assert!(image::load_from_memory(&out[0]).unwrap().as_luma8().is_some());
    }
    /// A grey desk with a white page on it, tilted, with lines of text.
    fn page_on_desk(corners: [(f32, f32); 4]) -> RgbImage {
        let (w, h) = (900u32, 700u32);
        let mut img = RgbImage::from_pixel(w, h, Rgb([70, 70, 75]));
        let flat = lined_page(0.0); // 900x1200 white page with text
        // Map the page's corners onto the quad.
        let src = [(0.0, 0.0), (899.0, 0.0), (899.0, 1199.0), (0.0, 1199.0)];
        let projection = Projection::from_control_points(src, corners).unwrap();
        let mut warped = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        let mut mask = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        imageproc::geometric_transformations::warp_into(&flat, &projection, Interpolation::Bilinear, Rgb([0, 0, 0]), &mut warped);
        let white = RgbImage::from_pixel(900, 1200, Rgb([255, 255, 255]));
        imageproc::geometric_transformations::warp_into(&white, &projection, Interpolation::Nearest, Rgb([0, 0, 0]), &mut mask);
        for y in 0..h {
            for x in 0..w {
                if mask.get_pixel(x, y)[0] > 128 {
                    img.put_pixel(x, y, *warped.get_pixel(x, y));
                }
            }
        }
        img
    }

    #[test]
    fn a_page_on_a_desk_is_found_and_straightened() {
        let corners = [(150.0, 60.0), (700.0, 100.0), (730.0, 640.0), (110.0, 600.0)];
        let img = page_on_desk(corners);
        let found = find_page_corners(&img).expect("the page");
        for (f, c) in found.iter().zip(corners) {
            assert!((f.0 - c.0).abs() < 25.0 && (f.1 - c.1).abs() < 25.0, "corner {f:?} vs {c:?}");
        }
        let mut png = Vec::new();
        DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let cut = crop_to_page(&png).unwrap().expect("a cut page");
        let out = image::load_from_memory(&cut).unwrap().to_rgb8();
        // About 550 wide and 540 high, and nearly all paper: the desk is gone.
        assert!(out.width() > 450 && out.width() < 700 && out.height() > 450 && out.height() < 700, "{}x{}", out.width(), out.height());
        let bright = out.pixels().filter(|p| p[0] > 150).count() as f64 / (out.width() * out.height()) as f64;
        assert!(bright > 0.8, "mostly paper: {bright}");
    }

    #[test]
    fn a_turned_page_and_a_picture_with_no_page_are_handled() {
        // Turned about 30 degrees.
        let corners = [(450.0, 40.0), (800.0, 350.0), (450.0, 660.0), (100.0, 350.0)];
        let found = find_page_corners(&page_on_desk(corners)).expect("a turned page");
        let mut sorted: Vec<_> = found.to_vec();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(sorted[0].0 < 140.0 && sorted[3].0 > 760.0, "{sorted:?}");
        // Only desk: no page.
        let desk = RgbImage::from_pixel(900, 700, Rgb([70, 70, 75]));
        assert!(find_page_corners(&desk).is_none());
        let mut png = Vec::new();
        DynamicImage::ImageRgb8(desk).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert!(crop_to_page(&png).unwrap().is_none());
        assert!(crop_to_page(b"not a picture").is_err());
    }

    /// A real page of text photographed the way a document camera sees it (on a dark desk, tilted, upside down,
    /// blurred and noisy), put through the camera pipeline and read: how much of the text comes out?
    /// `cargo test --release camera_pipeline_reads_a_photographed_page -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn camera_pipeline_reads_a_photographed_page() {
        let pdf = std::env::var("SM_TEST_PDF").unwrap_or_else(|_| r"D:\Projects\ScanMaster\scratch_regression\dtwain_repo\TwainSpecification\TWAIN-2.5-Features.pdf".to_string());
        let bytes = std::fs::read(&pdf).expect("a PDF");
        let pages = crate::pdf_render::render_all_blocking(&bytes, 200).expect("render");
        let page_png = &pages[pages.len().min(6) - 1];
        let flat = image::load_from_memory(page_png).unwrap().to_rgb8();
        let reference = crate::ocr_windows::recognize_blocking(page_png, "en").map(|r| r.text).unwrap_or_default();
        println!("flat page {}x{}; reference OCR {} chars", flat.width(), flat.height(), reference.len());
        // The desk and the page, seen from a tilted camera.
        let (w, h) = (3264u32, 2448u32);
        let (pw, ph) = (flat.width() as f32 - 1.0, flat.height() as f32 - 1.0);
        let corners = [(700.0, 120.0), (2400.0, 170.0), (2350.0, 2300.0), (610.0, 2250.0)];
        // How the page is lying: 0 the right way up, 180 upside down, 90 and 270 on their sides.
        let src = match std::env::var("SM_TEST_TURN").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(180) {
            0 => [(0.0, 0.0), (pw, 0.0), (pw, ph), (0.0, ph)],
            90 => [(0.0, ph), (0.0, 0.0), (pw, 0.0), (pw, ph)],
            270 => [(pw, 0.0), (pw, ph), (0.0, ph), (0.0, 0.0)],
            _ => [(pw, ph), (0.0, ph), (0.0, 0.0), (pw, 0.0)],
        };
        let projection = Projection::from_control_points(src, corners).unwrap();
        let mut desk = RgbImage::from_fn(w, h, |x, y| Rgb([(70 + (x / 60 + y / 60) % 7) as u8, 72, 76]));
        let mut warped = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        let mut mask = RgbImage::from_pixel(w, h, Rgb([0, 0, 0]));
        imageproc::geometric_transformations::warp_into(&flat, &projection, Interpolation::Bilinear, Rgb([0, 0, 0]), &mut warped);
        let white = RgbImage::from_pixel(flat.width(), flat.height(), Rgb([255, 255, 255]));
        imageproc::geometric_transformations::warp_into(&white, &projection, Interpolation::Nearest, Rgb([0, 0, 0]), &mut mask);
        for y in 0..h {
            for x in 0..w {
                if mask.get_pixel(x, y)[0] > 128 {
                    // Light falls off to one side.
                    let shade = 1.0 - 0.25 * (x as f32 / w as f32);
                    let p = warped.get_pixel(x, y);
                    desk.put_pixel(x, y, Rgb([(p[0] as f32 * shade) as u8, (p[1] as f32 * shade) as u8, (p[2] as f32 * shade) as u8]));
                }
            }
        }
        let photo = imageproc::filter::gaussian_blur_f32(&desk, 0.8);
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode_image(&photo).unwrap();
        std::fs::write(std::env::temp_dir().join("camera_sim_photo.jpg"), &jpeg).unwrap();

        let read = |label: &str, bytes: &[u8]| {
            let text = crate::ocr_windows::recognize_blocking(bytes, "en").map(|r| r.text).unwrap_or_default();
            println!("{label}: {} chars: {}", text.len(), text.chars().take(120).collect::<String>().replace('\n', " | "));
            text
        };
        read("1. photo read as it is", &jpeg);
        let cut = crop_to_page(&jpeg).unwrap();
        println!("page found: {}", cut.is_some());
        let cut = cut.unwrap_or_else(|| jpeg.clone());
        if let Ok(img) = image::load_from_memory(&cut) {
            println!("cut page {}x{}", img.width(), img.height());
        }
        read("2. cut to the page", &cut);
        let turned = turn_upright(&cut).unwrap();
        println!("turned: {:?}", turned.as_ref().map(|t| t.1));
        let upright = turned.map(|t| t.0).unwrap_or(cut);
        std::fs::write(std::env::temp_dir().join("camera_sim_upright.jpg"), &upright).unwrap();
        let upright_text = read("3. turned upright", &upright);
        let final_text = upright_text.clone();
        // How much of the reference text was recovered (words in common).
        let words = |t: &str| t.split_whitespace().map(|w| w.to_lowercase()).collect::<std::collections::HashSet<_>>();
        let r = words(&reference);
        for (label, text) in [("turned upright", &upright_text)] {
            let common = r.intersection(&words(text)).count();
            println!("words in common with a clean scan, {label}: {common} of {} ({:.0}%)", r.len(), 100.0 * common as f64 / r.len().max(1) as f64);
        }
    }

    /// The photo `live_camera_session` saved (%TEMP%\camera_photo.jpg) through the camera pipeline.
    #[test]
    #[ignore]
    fn real_camera_photo_pipeline() {
        let bytes = std::fs::read(std::env::temp_dir().join("camera_photo.jpg")).expect("a photo");
        let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let live = {
            let (small, _) = shrink(&img, 480);
            small
        };
        let view = crate::page_guide::analyse(&live);
        println!("guide sees {:?} -> {:?}", view, crate::page_guide::State::of(view));
        println!("page corners {:?}", find_page_corners(&img));
        let t = std::time::Instant::now();
        let cut = crop_to_page(&bytes).unwrap();
        println!("crop {:?} in {} ms", cut.as_ref().map(|c| c.len()), t.elapsed().as_millis());
        let cut = cut.unwrap_or_else(|| bytes.clone());
        let t = std::time::Instant::now();
        let turned = turn_upright(&cut).unwrap();
        println!("turn {:?} in {} ms", turned.as_ref().map(|t| t.1), t.elapsed().as_millis());
        let upright = turned.map(|t| t.0).unwrap_or(cut);
        std::fs::write(std::env::temp_dir().join("camera_real_upright.jpg"), &upright).unwrap();
        let t = std::time::Instant::now();
        let text = crate::ocr_windows::recognize_blocking(&upright, "en").map(|r| r.text).unwrap_or_default();
        println!("windows ocr {} chars in {} ms", text.len(), t.elapsed().as_millis());
        println!("{}", text.chars().take(700).collect::<String>());
        let raw = crate::ocr_windows::recognize_blocking(&bytes, "en").map(|r| r.text).unwrap_or_default();
        println!("--- raw photo read as it is: {} chars", raw.len());
    }

    /// Each Preferences > Scanning clean-up on its own, on the camera page `real_camera_photo_pipeline` made:
    /// how much of the text is still read?
    #[test]
    #[ignore]
    fn real_page_with_each_cleanup() {
        let upright = std::fs::read(std::env::temp_dir().join("camera_real_upright.jpg")).expect("run real_camera_photo_pipeline first");
        let words = |t: &str| t.split_whitespace().map(|w| w.to_lowercase()).collect::<std::collections::HashSet<_>>();
        let read = |bytes: &[u8]| crate::ocr_windows::recognize_blocking(bytes, "en").map(|r| r.text).unwrap_or_default();
        let base = words(&read(&upright));
        println!("baseline {} words", base.len());
        let score = |bytes: &[u8]| {
            let w = words(&read(bytes));
            format!("{} words, {:.0}% of baseline", w.len(), 100.0 * base.intersection(&w).count() as f64 / base.len().max(1) as f64)
        };
        for (i, (_, label)) in OPTIONS.iter().enumerate() {
            let mut p = ScanProcessing::default();
            p.on[i] = true;
            let t = std::time::Instant::now();
            match p.process(&upright, None) {
                Ok(out) => println!("{:<34} {} page(s), {} ({} ms)", label, out.len(), out.iter().map(|o| score(o)).collect::<Vec<_>>().join(" / "), t.elapsed().as_millis()),
                Err(e) => println!("{label}: {e}"),
            }
        }
        let all = ScanProcessing { on: [true; 13] };
        match all.process(&upright, None) {
            Ok(out) => println!("ALL ON: {} page(s), {}", out.len(), out.iter().map(|o| score(o)).collect::<Vec<_>>().join(" / ")),
            Err(e) => println!("ALL ON: {e}"),
        }
    }

}
