//! Scanned-image preprocessing - Rust port of a real subset of
//! `legacy/ScanMaster.Core/Scanning/ImageProcessor.cs`.
//!
//! **Real, deliberate scope cut, not silently incomplete**: `ImageProcessor.cs`
//! has 13 operations built on OpenCV (Hough probabilistic line segments,
//! contour/perspective transforms, non-local-means denoising, adaptive
//! thresholding). This pass ports the 4 most foundational/commonly-used
//! ones with a genuine, verified `image`/`imageproc` equivalent:
//! `split_facing_pages`, `fix_inverted_colors`, `convert_to_black_and_white`,
//! and `deskew`. The other 9 (`StraightenLines`, `CorrectTrapezoid`,
//! `DetectPageEdges`, `WhitenBackground`, `ReduceNoise`, `RemoveMotionBlur`,
//! `RemoveColorMarks`, `CorrectResolution`, `CorrectOrientation`'s 90°
//! rotation case) are real follow-up work, not attempted here - several
//! need genuine contour/perspective-transform support `imageproc` doesn't
//! provide out of the box (confirmed by reading its module list before
//! choosing this scope, not guessed).
//!
//! **`deskew` is a real, different algorithm from `ApplyDeskew`, not a
//! simplification of the same one**: the C# original uses OpenCV's
//! `HoughLinesP` (probabilistic Hough - returns finite line SEGMENTS with a
//! minimum length and maximum gap). `imageproc::hough::detect_lines` is the
//! standard (non-probabilistic) Hough transform - it returns infinite polar
//! lines with vote counts, no segment-length/gap filtering at all (confirmed
//! by reading `imageproc`'s own `hough.rs` source before writing this, not
//! assumed equivalent). The angle-based skew-detection logic downstream
//! (collect near-horizontal line angles, take the median, rotate by
//! that) is a faithful port of the C# original's own approach; only the
//! line-detection primitive underneath it is genuinely different.

// Not wired into any menu/command yet - same staging as the other
// scanning/OCR modules.
#![allow(dead_code)]

use image::{DynamicImage, GrayImage, Luma};
use imageproc::contrast::{otsu_level, threshold, ThresholdType};
use imageproc::geometric_transformations::{rotate_about_center_no_crop, Interpolation};
use imageproc::hough::{detect_lines, LineDetectionOptions};

/// Split a landscape image into left/right halves (book-spread scans) -
/// direct port of `ApplySplitFacingPages`. Portrait images pass through
/// unchanged, matching the C# original's "nothing to split" early return.
pub fn split_facing_pages(source: &DynamicImage) -> Vec<DynamicImage> {
    let (w, h) = (source.width(), source.height());
    if w <= h {
        return vec![source.clone()];
    }
    let half_w = w / 2;
    let left = source.crop_imm(0, 0, half_w, h);
    let right = source.crop_imm(half_w, 0, w - half_w, h);
    vec![left, right]
}

/// Invert the image if it looks like white-text-on-dark-background - direct
/// port of `ApplyFixInvertedColors`'s mean-brightness heuristic (mean gray
/// value under 128 means "probably inverted").
pub fn fix_inverted_colors(source: &DynamicImage) -> DynamicImage {
    let gray = source.to_luma8();
    let sum: u64 = gray.pixels().map(|p| p[0] as u64).sum();
    let mean = sum as f64 / (gray.width() as u64 * gray.height() as u64).max(1) as f64;
    if mean < 128.0 {
        let mut inverted = source.clone();
        inverted.invert();
        inverted
    } else {
        source.clone()
    }
}

/// Otsu-threshold to pure black/white - direct port of
/// `ApplyConvertToBlackAndWhite`.
pub fn convert_to_black_and_white(source: &DynamicImage) -> DynamicImage {
    let gray = source.to_luma8();
    let level = otsu_level(&gray);
    let bw = threshold(&gray, level, ThresholdType::Binary);
    DynamicImage::ImageLuma8(bw)
}

/// Detect and correct small rotational skew via Hough line detection -
/// faithful port of `ApplyDeskew`'s angle-detection/rotation logic (see
/// this module's own doc comment for the real line-detection algorithm
/// difference underneath it).
pub fn deskew(source: &DynamicImage) -> DynamicImage {
    let gray = source.to_luma8();
    let level = otsu_level(&gray);
    // Binary + inverted, matching the C# original: ink becomes the
    // foreground (non-zero) that Hough line detection votes on.
    let mut binary = threshold(&gray, level, ThresholdType::Binary);
    invert_mut(&mut binary);

    let options = LineDetectionOptions { vote_threshold: 100, suppression_radius: 8 };
    let lines = detect_lines(&binary, options);
    if lines.is_empty() {
        return source.clone();
    }

    // Collect near-horizontal line angles (matching the C# original's
    // "within ±30° of horizontal" filter). `imageproc`'s `angle_in_degrees`
    // is the Hough NORMAL angle (from `r = x*cos(θ) + y*sin(θ)`), confirmed
    // by reading `detect_lines`'s accumulator code directly - NOT the
    // line's own direction the way the C#/OpenCV `HoughLinesP` angle is.
    // A horizontal line's normal points straight down, so horizontal
    // lines report `angle_in_degrees` near 90, not near 0 - verified
    // empirically too, via a throwaway diagnostic example before trusting
    // this, not assumed from the doc comment alone (which is misleadingly
    // worded). The needed rotation is therefore `90 - angle_in_degrees`.
    let mut angles: Vec<f32> = lines
        .iter()
        .filter_map(|l| {
            let deg = l.angle_in_degrees as f32;
            let skew = 90.0 - deg;
            if skew.abs() < 30.0 {
                Some(skew)
            } else {
                None
            }
        })
        .collect();

    if angles.is_empty() {
        return source.clone();
    }

    angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_angle = angles[angles.len() / 2];

    // Don't correct noise-level angles, matching the C# original's 0.1°
    // threshold.
    if median_angle.abs() < 0.1 {
        return source.clone();
    }

    let rotated = rotate_about_center_no_crop(
        &source.to_rgb8(),
        median_angle.to_radians(),
        Interpolation::Bilinear,
        image::Rgb([255, 255, 255]),
    );
    DynamicImage::ImageRgb8(rotated)
}

fn invert_mut(img: &mut GrayImage) {
    for p in img.pixels_mut() {
        *p = Luma([255 - p[0]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn text_like_image(w: u32, h: u32) -> RgbImage {
        // A real synthetic "page": several horizontal black bars (stand-ins
        // for text lines) on a white background, spaced like real text
        // lines - enough structure for Hough line detection to find real
        // near-horizontal lines, without needing an actual font renderer
        // in this unit test.
        let mut img = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
        let mut y = 20;
        while y + 3 < h {
            for x in 10..(w - 10) {
                for dy in 0..3 {
                    img.put_pixel(x, y + dy, Rgb([0, 0, 0]));
                }
            }
            y += 25;
        }
        img
    }

    #[test]
    fn split_facing_pages_splits_landscape_and_passes_through_portrait() {
        let landscape = DynamicImage::ImageRgb8(RgbImage::from_pixel(200, 100, Rgb([255, 255, 255])));
        let split = split_facing_pages(&landscape);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].width(), 100);
        assert_eq!(split[1].width(), 100);

        let portrait = DynamicImage::ImageRgb8(RgbImage::from_pixel(100, 200, Rgb([255, 255, 255])));
        let unsplit = split_facing_pages(&portrait);
        assert_eq!(unsplit.len(), 1);
        assert_eq!(unsplit[0].width(), 100);
    }

    #[test]
    fn fix_inverted_colors_inverts_dark_images_and_leaves_light_ones_alone() {
        let dark = DynamicImage::ImageRgb8(RgbImage::from_pixel(20, 20, Rgb([10, 10, 10])));
        let fixed = fix_inverted_colors(&dark);
        let px = fixed.to_rgb8().get_pixel(0, 0).0;
        assert!(px[0] > 200, "expected inverted (light) pixel, got {px:?}");

        let light = DynamicImage::ImageRgb8(RgbImage::from_pixel(20, 20, Rgb([240, 240, 240])));
        let unchanged = fix_inverted_colors(&light);
        let px2 = unchanged.to_rgb8().get_pixel(0, 0).0;
        assert!(px2[0] > 200, "expected light image to stay light, got {px2:?}");
    }

    #[test]
    fn convert_to_black_and_white_produces_only_pure_black_and_white_pixels() {
        let img = DynamicImage::ImageRgb8(text_like_image(100, 100));
        let bw = convert_to_black_and_white(&img);
        let gray = bw.to_luma8();
        for p in gray.pixels() {
            assert!(p[0] == 0 || p[0] == 255, "expected pure B/W, got {}", p[0]);
        }
    }

    #[test]
    fn deskew_corrects_a_known_rotation_of_a_real_synthetic_page() {
        let page = DynamicImage::ImageRgb8(text_like_image(400, 400));
        // Rotate by a known, real angle using `image`'s own generic
        // rotation (independent of `deskew`'s own rotation code path -
        // this is what proves `deskew` corrects a REAL skew, not just
        // "returns something").
        let skewed = DynamicImage::ImageRgb8(imageproc::geometric_transformations::rotate_about_center(
            &page.to_rgb8(),
            5.0f32.to_radians(),
            Interpolation::Bilinear,
            Rgb([255, 255, 255]),
        ));

        let corrected = deskew(&skewed);

        // Re-run Hough line detection on the corrected image and confirm
        // the dominant near-horizontal angle is now close to 0 - the same
        // real measurement `deskew` itself uses internally, applied
        // independently here as the test's own verification step.
        let gray = corrected.to_luma8();
        let level = otsu_level(&gray);
        let mut binary = threshold(&gray, level, ThresholdType::Binary);
        invert_mut(&mut binary);
        let lines = detect_lines(&binary, LineDetectionOptions { vote_threshold: 100, suppression_radius: 8 });
        let mut angles: Vec<f32> = lines
            .iter()
            .filter_map(|l| {
                let deg = l.angle_in_degrees as f32;
                let skew = 90.0 - deg;
                if skew.abs() < 30.0 {
                    Some(skew)
                } else {
                    None
                }
            })
            .collect();
        assert!(!angles.is_empty(), "expected detectable near-horizontal lines after deskew");
        angles.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let residual = angles[angles.len() / 2];
        assert!(residual.abs() < 1.0, "expected residual skew under 1 degree after correction, got {residual}");
    }
}
