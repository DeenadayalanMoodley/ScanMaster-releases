//! Reading order for the text lines an OCR detector finds. PP-OCR lists lines from the top of
//! the page down, so a page printed in columns is read straight across them.
//!
//! [`column_order`] changes the order only where it is confident there are columns: a clear
//! vertical gap with several lines of running text on each side. Everything else (single
//! columns, tables, invoices, forms) keeps the order it came in.

/// One detected line, as the corners the detector gave (any number of points, top edge first).
pub type Quad = Vec<(f32, f32)>;

/// A column must have at least this many lines.
const MIN_LINES: usize = 4;
/// Running text, not table cells: the usual line is this many times wider than it is tall...
const MIN_WIDTH_TO_HEIGHT: f32 = 10.0;
/// ...and fills this much of its column's width.
const MIN_FILL: f32 = 0.6;

#[derive(Clone, Copy)]
struct Line {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

/// The indices of `quads` in the order they should be read. With `right_to_left` (Arabic and
/// the like) the right-hand column comes first.
pub fn column_order(quads: &[Quad], right_to_left: bool) -> Vec<usize> {
    let lines = straightened(quads);
    let heights: Vec<f32> = lines.iter().map(|l| l.bottom - l.top).collect();
    let gap = median(heights) * 0.3;
    let all: Vec<usize> = (0..quads.len()).collect();
    order(&lines, &all, gap, right_to_left)
}

/// The lines as upright boxes, with the page's tilt taken out so a gap between columns stays
/// a straight gap.
fn straightened(quads: &[Quad]) -> Vec<Line> {
    // The slope of the top edge of each line that is long enough to measure it.
    let slopes: Vec<f32> = quads
        .iter()
        .filter(|q| q.len() >= 4)
        .filter_map(|q| {
            let (dx, dy) = (q[1].0 - q[0].0, q[1].1 - q[0].1);
            let height = (q[3].1 - q[0].1).abs();
            (dx > height * 5.0).then(|| dy / dx)
        })
        .collect();
    let angle = median(slopes).atan();
    let (sin, cos) = angle.sin_cos();
    quads
        .iter()
        .map(|quad| {
            let mut line = Line { left: f32::MAX, right: f32::MIN, top: f32::MAX, bottom: f32::MIN };
            let n = quad.len().max(1) as f32;
            let cx = quad.iter().map(|p| p.0).sum::<f32>() / n;
            let cy = quad.iter().map(|p| p.1).sum::<f32>() / n;
            // Turn the centre back, and keep the line's own length and height.
            let (x, y) = (cx * cos + cy * sin, cy * cos - cx * sin);
            for &(px, py) in quad {
                let (dx, dy) = (px - cx, py - cy);
                let (rx, ry) = (x + dx * cos + dy * sin, y + dy * cos - dx * sin);
                line.left = line.left.min(rx);
                line.right = line.right.max(rx);
                line.top = line.top.min(ry);
                line.bottom = line.bottom.max(ry);
            }
            line
        })
        .collect()
}

fn median(mut values: Vec<f32>) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    values[values.len() / 2]
}

/// One side of a gap looks like a column of running text.
fn is_column(lines: &[Line], side: &[usize]) -> bool {
    if side.len() < MIN_LINES {
        return false;
    }
    let left = side.iter().map(|&i| lines[i].left).fold(f32::MAX, f32::min);
    let right = side.iter().map(|&i| lines[i].right).fold(f32::MIN, f32::max);
    let widths = median(side.iter().map(|&i| lines[i].right - lines[i].left).collect());
    let shapes = median(side.iter().map(|&i| (lines[i].right - lines[i].left) / (lines[i].bottom - lines[i].top).max(1.0)).collect());
    shapes >= MIN_WIDTH_TO_HEIGHT && widths >= (right - left) * MIN_FILL
}

/// The two sides run beside each other, not one below the other.
fn side_by_side(lines: &[Line], a: &[usize], b: &[usize]) -> bool {
    let span = |side: &[usize]| {
        let top = side.iter().map(|&i| lines[i].top).fold(f32::MAX, f32::min);
        let bottom = side.iter().map(|&i| lines[i].bottom).fold(f32::MIN, f32::max);
        (top, bottom)
    };
    let ((a_top, a_bottom), (b_top, b_bottom)) = (span(a), span(b));
    a_bottom.min(b_bottom) - a_top.max(b_top) > 0.5 * (a_bottom - a_top).min(b_bottom - b_top)
}

/// A stretch of the page between lines that cross the gap: either two columns or left alone.
enum Band {
    Columns(Vec<usize>, Vec<usize>),
    Plain(Vec<usize>),
}

/// The bands of `set` around the best gap between columns, or `None` where there is no such gap.
/// `depth` is how many more gaps may be looked for inside one side (three or four columns).
fn split(lines: &[Line], set: &[usize], gap: f32, depth: u8) -> Option<Vec<Band>> {
    if set.len() < MIN_LINES * 2 {
        return None;
    }
    let reads_as_text = |side: &[usize]| is_column(lines, side) || (depth > 0 && split(lines, side, gap, depth - 1).is_some());
    // Try a gap just after the end of each line; keep the one that puts the most lines in
    // columns, then the one the fewest lines cross.
    let mut best: Option<(usize, usize, Vec<Band>)> = None;
    for &candidate in set {
        let start = lines[candidate].right;
        let end = start + gap;
        let mut crossing: Vec<usize> = set.iter().copied().filter(|&i| lines[i].right > start && lines[i].left < end).collect();
        crossing.sort_by(|&a, &b| lines[a].top.total_cmp(&lines[b].top));
        let mut edges: Vec<f32> = crossing.iter().map(|&i| (lines[i].top + lines[i].bottom) / 2.0).collect();
        edges.push(f32::MAX);
        let mut bands = Vec::new();
        let mut in_columns = 0;
        let mut above = f32::MIN;
        for (n, &below) in edges.iter().enumerate() {
            let band: Vec<usize> = set
                .iter()
                .copied()
                .filter(|i| !crossing.contains(i))
                .filter(|&i| {
                    let middle = (lines[i].top + lines[i].bottom) / 2.0;
                    middle >= above && middle < below
                })
                .collect();
            above = below;
            let (left, right): (Vec<usize>, Vec<usize>) = band.iter().copied().partition(|&i| lines[i].right <= start);
            if !left.is_empty() && !right.is_empty() && side_by_side(lines, &left, &right) && reads_as_text(&left) && reads_as_text(&right) {
                in_columns += band.len();
                bands.push(Band::Columns(left, right));
            } else {
                bands.push(Band::Plain(band));
            }
            if let Some(&line) = crossing.get(n) {
                bands.push(Band::Plain(vec![line]));
            }
        }
        let better = in_columns > 0
            && best.as_ref().is_none_or(|(most, fewest, _)| in_columns > *most || (in_columns == *most && crossing.len() < *fewest));
        if better {
            best = Some((in_columns, crossing.len(), bands));
        }
    }
    best.map(|(_, _, bands)| bands)
}

fn order(lines: &[Line], set: &[usize], gap: f32, right_to_left: bool) -> Vec<usize> {
    let Some(bands) = split(lines, set, gap, 1) else { return set.to_vec() };
    let mut out = Vec::with_capacity(set.len());
    for band in bands {
        match band {
            // Each side may itself hold columns (three or more across the page).
            Band::Columns(left, right) => {
                let (first, second) = if right_to_left { (right, left) } else { (left, right) };
                out.extend(order(lines, &first, gap, right_to_left));
                out.extend(order(lines, &second, gap, right_to_left));
            }
            Band::Plain(band) => out.extend(band),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(x: f32, y: f32, width: f32) -> Quad {
        vec![(x, y), (x + width, y), (x + width, y + 40.0), (x, y + 40.0)]
    }

    /// Lines row by row across `columns` columns, as PP-OCR lists them.
    fn rows(columns: &[(f32, f32)], count: usize, top: f32) -> Vec<Quad> {
        (0..count).flat_map(|r| columns.iter().map(move |&(x, w)| quad(x, top + r as f32 * 60.0, w))).collect()
    }

    fn down_each(columns: usize, count: usize, first: usize) -> Vec<usize> {
        (0..columns).flat_map(|c| (0..count).map(move |r| first + r * columns + c)).collect()
    }

    #[test]
    fn two_columns_are_read_one_after_the_other() {
        let page = rows(&[(100.0, 900.0), (1100.0, 900.0)], 8, 100.0);
        assert_eq!(column_order(&page, false), down_each(2, 8, 0));
    }

    #[test]
    fn a_right_to_left_page_starts_with_the_right_column() {
        let page = rows(&[(100.0, 900.0), (1100.0, 900.0)], 5, 100.0);
        assert_eq!(column_order(&page, true), vec![1, 3, 5, 7, 9, 0, 2, 4, 6, 8]);
    }

    #[test]
    fn three_columns() {
        let page = rows(&[(100.0, 600.0), (750.0, 600.0), (1400.0, 600.0)], 6, 100.0);
        assert_eq!(column_order(&page, false), down_each(3, 6, 0));
    }

    #[test]
    fn a_heading_and_footer_across_both_columns_stay_in_place() {
        let mut page = vec![quad(300.0, 0.0, 1400.0)];
        page.extend(rows(&[(100.0, 900.0), (1100.0, 900.0)], 6, 100.0));
        page.push(quad(600.0, 900.0, 800.0));
        let mut expected = vec![0];
        expected.extend(down_each(2, 6, 1));
        expected.push(13);
        assert_eq!(column_order(&page, false), expected);
    }

    #[test]
    fn a_tilted_page_is_still_two_columns() {
        let turn = |q: Quad| -> Quad {
            let (sin, cos) = 2.0_f32.to_radians().sin_cos();
            q.into_iter().map(|(x, y)| (x * cos - y * sin, x * sin + y * cos)).collect()
        };
        let page: Vec<Quad> = rows(&[(100.0, 900.0), (1040.0, 900.0)], 30, 100.0).into_iter().map(turn).collect();
        assert_eq!(column_order(&page, false), down_each(2, 30, 0));
    }

    #[test]
    fn one_column_and_tables_keep_their_order() {
        let single = rows(&[(100.0, 1800.0)], 12, 100.0);
        assert_eq!(column_order(&single, false), (0..12).collect::<Vec<_>>());
        // Item, quantity, price, total.
        let table = rows(&[(100.0, 420.0), (900.0, 60.0), (1300.0, 200.0), (1800.0, 220.0)], 8, 100.0);
        assert_eq!(column_order(&table, false), (0..32).collect::<Vec<_>>());
        // A list of labels and answers.
        let form = rows(&[(100.0, 250.0), (700.0, 900.0)], 8, 100.0);
        assert_eq!(column_order(&form, false), (0..16).collect::<Vec<_>>());
        // A big table is answered quickly and left alone.
        let big = rows(&[(100.0, 200.0), (500.0, 200.0), (900.0, 200.0), (1300.0, 200.0), (1700.0, 200.0)], 60, 100.0);
        assert_eq!(column_order(&big, false), (0..300).collect::<Vec<_>>());
        assert!(column_order(&[], false).is_empty());
    }
}
