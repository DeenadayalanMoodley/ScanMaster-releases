//! "Check AI Description": a sample picture whose contents are known (a red circle, a blue
//! square and a green triangle on white), and how much of it a model's description got right.

pub const PROMPT: &str = "Name each shape in this picture and give its colour, one shape to a line.";

/// The sample picture, as PNG.
pub fn sample_picture() -> Vec<u8> {
    let mut img = image::RgbImage::from_pixel(600, 240, image::Rgb([255, 255, 255]));
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let (x, y) = (i64::from(x), i64::from(y));
        if (x - 110).pow(2) + (y - 120).pow(2) <= 80 * 80 {
            *pixel = image::Rgb([220, 20, 20]);
        } else if (220..=380).contains(&x) && (40..=200).contains(&y) {
            *pixel = image::Rgb([20, 60, 220]);
        } else if (40..=200).contains(&y) && (x - 490).abs() * 2 <= y - 40 {
            *pixel = image::Rgb([20, 150, 40]);
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).expect("writing a PNG to memory");
    out.into_inner()
}

const SHAPES: [(&str, &[&str], &str); 3] = [
    ("red", &["circle", "disc", "disk"], "red circle"),
    ("blue", &["square"], "blue square"),
    ("green", &["triangle"], "green triangle"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    Partly,
    Failed,
}

/// The verdict on `reply`, and the shapes it did not get (colour and shape named together).
pub fn grade(reply: &str) -> (Verdict, Vec<&'static str>) {
    let lower = reply.to_lowercase().replace(" and ", "\n");
    let parts: Vec<&str> = lower.split(['\n', ',', ';', '.']).collect();
    let missed: Vec<&'static str> = SHAPES
        .iter()
        .filter(|(colour, names, _)| !parts.iter().any(|p| p.contains(colour) && names.iter().any(|n| p.contains(n))))
        .map(|(_, _, whole)| *whole)
        .collect();
    let verdict = match missed.len() {
        0 => Verdict::Passed,
        3 => Verdict::Failed,
        _ => Verdict::Partly,
    };
    (verdict, missed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_graded_by_colour_and_shape_together() {
        assert_eq!(grade("1. Red circle\n2. Blue square\n3. Green triangle").0, Verdict::Passed);
        assert_eq!(grade("There is a red circle, a blue square and a green triangle.").0, Verdict::Passed);
        assert_eq!(grade("A red square, a blue circle and a green triangle"), (Verdict::Partly, vec!["red circle", "blue square"]));
        assert_eq!(grade("I can't see images.").0, Verdict::Failed);
    }

    #[test]
    fn the_sample_has_the_three_colours_on_white() {
        let img = image::load_from_memory(&sample_picture()).unwrap().to_rgb8();
        assert_eq!(img.get_pixel(110, 120).0, [220, 20, 20]);
        assert_eq!(img.get_pixel(300, 120).0, [20, 60, 220]);
        assert_eq!(img.get_pixel(490, 180).0, [20, 150, 40]);
        assert_eq!(img.get_pixel(5, 5).0, [255, 255, 255]);
    }
}
