//! Telling someone, as the camera watches, whether their page is in view and
//! which way to move it: "Page in view", "Move the page a little to the left",
//! "I can't see a page", "The page looks upside down. Turn it around."
//!
//! `analyse` looks at one frame of the camera and says what it sees: nothing
//! that looks like a page, or a page, with how much of it is probably cut off
//! by the edge of the picture. `Guide` turns what is seen, frame after frame,
//! into the few words worth saying: only once what is seen has stayed the same
//! for a moment (a hand crossing the page is not a page that has gone), only
//! when it changes, and, while a problem is still there, again now and then.
//! The directions are the camera's own: left is the left of what it shows.
//!
//! It is forgiving, because someone who cannot see the page cannot place it to
//! the centimetre: a page that just touches the edge of the picture, and has
//! lost only a sliver, is in view. How much is lost is worked out from the
//! sides that are not cut off and the shapes of pages (A4 and Letter).

use image::RgbImage;

/// What a camera frame shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum View {
    /// Nothing that looks like a page.
    Empty,
    /// A page: which of the picture's edges it runs off, the part of it probably cut off (0 to 1), and
    /// whether it nearly fills the picture.
    Page { left: bool, right: bool, top: bool, bottom: bool, missing: f32, snug: bool },
}

/// Less than this of a page cut off is not worth mentioning.
const NEGLIGIBLE: f32 = 0.04;
/// Less than this is "a little".
const A_LITTLE: f32 = 0.10;

/// The page's shape, the long side over the short: A4 (Letter, at 1.29, is close enough that a complete Letter
/// page touching an edge is told to move "a little", which does no harm).
const PAGE_RATIO: f32 = 1.414;

/// How much of a page whose visible length is `visible`, along the side that is cut off, is probably lost,
/// given the complete length `known` of the other side.
fn missing_fraction(known: f32, visible: f32) -> f32 {
    // The whole side is one of these (page upright or lying down), and not shorter than what is seen.
    let total = [known * PAGE_RATIO, known / PAGE_RATIO]
        .into_iter()
        .filter(|t| *t >= visible * 0.99)
        .fold(f32::MAX, f32::min);
    if total == f32::MAX || total <= 0.0 { 0.0 } else { ((total - visible) / total).clamp(0.0, 1.0) }
}

/// What `frame` shows.
pub(crate) fn analyse(frame: &RgbImage) -> View {
    // A small picture is plenty to find the page in.
    let small = if frame.width() > 320 {
        let h = (frame.height() as f32 * 320.0 / frame.width() as f32).max(1.0) as u32;
        image::imageops::resize(frame, 320, h, image::imageops::FilterType::Triangle)
    } else {
        frame.clone()
    };
    let grey = image::imageops::grayscale(&small);
    // Nothing is there when the picture is flat: a bare mat has no bright page against it, and no print on it.
    let mut histogram = [0u32; 256];
    for p in grey.pixels() {
        histogram[p[0] as usize] += 1;
    }
    let total = grey.width() * grey.height();
    let percentile = |fraction: f32| {
        let target = (total as f32 * fraction) as u32;
        let mut seen = 0;
        for (value, count) in histogram.iter().enumerate() {
            seen += count;
            if seen >= target {
                return value as i32;
            }
        }
        255
    };
    if percentile(0.95) - percentile(0.05) < 35 {
        return View::Empty;
    }
    let Some(corners) = crate::image_processing::find_page_corners(&small) else { return View::Empty };
    // The page runs off an edge when it covers some of that edge of the picture (a line of pixels just
    // inside it): found from the bright paper itself, not from the outline, which stops a little short of an edge.
    let level = imageproc::contrast::otsu_level(&grey);
    let (w, h) = (grey.width(), grey.height());
    let covered = |points: &mut dyn Iterator<Item = (u32, u32)>| {
        let (mut bright, mut n) = (0u32, 0u32);
        for (x, y) in points {
            n += 1;
            bright += u32::from(grey.get_pixel(x, y)[0] > level);
        }
        n > 0 && bright as f32 / n as f32 >= 0.12
    };
    // Three lines in from each edge, so one dark row (a shadow, a text line) does not hide it.
    let band = |a: u32| a.min(w.min(h) / 4);
    let left = covered(&mut (0..h).flat_map(|y| (1..=band(3)).map(move |x| (x, y))));
    let right = covered(&mut (0..h).flat_map(|y| (1..=band(3)).map(move |d| (w - 1 - d, y))));
    let top = covered(&mut (0..w).flat_map(|x| (1..=band(3)).map(move |y| (x, y))));
    let bottom = covered(&mut (0..w).flat_map(|x| (1..=band(3)).map(move |d| (x, h - 1 - d))));

    // How much of the page is in view, from the outline.
    let min_x = corners.iter().map(|c| c.0).fold(f32::MAX, f32::min);
    let max_x = corners.iter().map(|c| c.0).fold(f32::MIN, f32::max);
    let min_y = corners.iter().map(|c| c.1).fold(f32::MAX, f32::min);
    let max_y = corners.iter().map(|c| c.1).fold(f32::MIN, f32::max);
    let (page_w, page_h) = (max_x - min_x, max_y - min_y);
    let (cut_h, cut_v) = (left || right, top || bottom);
    let missing = match (cut_h, cut_v) {
        (false, false) => 0.0,
        // Both directions run off the picture: no telling how much, but not a little.
        (true, true) => 0.5,
        // Cut along its width: its height is whole and says how wide it should be.
        (true, false) => missing_fraction(page_h, page_w),
        (false, true) => missing_fraction(page_w, page_h),
    };
    let snug = !cut_h && !cut_v && (page_w > 0.92 * w as f32 || page_h > 0.92 * h as f32);
    View::Page { left, right, top, bottom, missing, snug }
}

/// What to say about a view, if anything is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// No page in view.
    NoPage,
    /// The whole page is in view.
    Good,
    /// The whole page is in view but nearly fills it, leaving no room for error.
    Snug,
    /// The page runs off the picture: what to do about it, and whether it is only a little.
    Move { words: String, minor: bool },
    /// The page is in view but turned: what to do about it.
    Turn(String),
}

impl State {
    pub(crate) fn of(view: View) -> State {
        let View::Page { left, right, top, bottom, missing, snug } = view else { return State::NoPage };
        if missing < NEGLIGIBLE {
            return if snug { State::Snug } else { State::Good };
        }
        // Off both sides at once, or most of it gone: no direction is simple.
        if (left && right) || (top && bottom) {
            return State::Move { words: "The page is bigger than the camera's view. Raise the camera, or use a smaller page.".to_string(), minor: false };
        }
        let mut parts: Vec<&str> = Vec::new();
        if right {
            parts.push("to the left");
        }
        if left {
            parts.push("to the right");
        }
        // The camera looks down with the top of its picture away from you.
        if bottom {
            parts.push("away from you");
        }
        if top {
            parts.push("towards you");
        }
        let minor = missing < A_LITTLE;
        State::Move { words: format!("Move the page {}{}.", if minor { "a little " } else { "" }, parts.join(" and ")), minor }
    }

    /// The words for turning a page that reads sideways or upside down: `turn` is how far (90, 180 or 270
    /// degrees clockwise) it must be turned to read upright.
    pub(crate) fn turn(turn: u32) -> Option<State> {
        Some(State::Turn(
            match turn {
                180 => "The page looks upside down. Turn it around.",
                90 => "The page is on its side. Turn it a quarter turn clockwise.",
                270 => "The page is on its side. Turn it a quarter turn anticlockwise.",
                _ => return None,
            }
            .to_string(),
        ))
    }

    /// Whether a picture of this is worth taking now: a page is there and what is cut off is little or nothing.
    pub(crate) fn worth_a_picture(&self) -> bool {
        match self {
            State::NoPage => false,
            State::Good | State::Snug | State::Turn(_) => true,
            State::Move { minor, .. } => *minor,
        }
    }

    fn words(&self) -> &str {
        match self {
            State::NoPage => "I can't see a page.",
            State::Good => "Page in view.",
            State::Snug => "Page in view, with very little room. Raise the camera a little if you can.",
            State::Move { words, .. } | State::Turn(words) => words,
        }
    }
}

/// Decides what is worth saying, frame after frame.
pub(crate) struct Guide {
    /// What is being seen, and since when (seconds).
    seen: Option<(State, f64)>,
    /// What was last said, and when.
    said: Option<(State, f64)>,
    started: Option<f64>,
    /// Whether "very little room" has been said: it is said once, then "Page in view" will do.
    told_snug: bool,
}

/// How long something must stay the same before it is said.
const SETTLE: f64 = 0.8;
/// A page that was in view and now seems not to be must stay so this long: a hand taken away, or a shadow
/// crossing, can make it look so for a moment.
const SETTLE_AFTER_GOOD: f64 = 1.6;
/// How soon a problem that is still there is said again.
const REPEAT_MOVE: f64 = 8.0;
const REPEAT_NO_PAGE: f64 = 15.0;
/// With no page at the start, how long to wait before saying so (the page may be on its way).
const FIRST_NO_PAGE: f64 = 2.0;

fn is_fine(state: &State) -> bool {
    matches!(state, State::Good | State::Snug)
}

impl Guide {
    pub(crate) fn new() -> Self {
        Guide { seen: None, said: None, started: None, told_snug: false }
    }

    /// Starts afresh (the guidance was turned on, or a new page is being waited for).
    pub(crate) fn reset(&mut self) {
        *self = Guide::new();
    }

    /// What is seen now, at `now` seconds: the words to say, if there are some.
    pub(crate) fn feed(&mut self, state: State, now: f64) -> Option<String> {
        let started = *self.started.get_or_insert(now);
        if self.seen.as_ref().is_none_or(|(s, _)| *s != state) {
            self.seen = Some((state.clone(), now));
        }
        let since = self.seen.as_ref().map_or(now, |(_, t)| *t);
        let settle = if self.said.as_ref().is_some_and(|(s, _)| is_fine(s)) && !is_fine(&state) { SETTLE_AFTER_GOOD } else { SETTLE };
        if now - since < settle {
            return None;
        }
        // With no page at the start, give the page time to arrive before saying so.
        if self.said.is_none() && state == State::NoPage && now - started < FIRST_NO_PAGE {
            return None;
        }
        let speak = match &self.said {
            None => true,
            // Going from fine to fine says nothing, except that "very little room" is worth saying once.
            Some((said, _)) if is_fine(said) && is_fine(&state) => state == State::Snug && !self.told_snug,
            Some((said, _)) if *said != state => true,
            Some((_, at)) => match state {
                State::Good | State::Snug => false,
                State::NoPage => now - at >= REPEAT_NO_PAGE,
                State::Move { .. } | State::Turn(_) => now - at >= REPEAT_MOVE,
            },
        };
        if !speak {
            return None;
        }
        let words = if state == State::Snug && self.told_snug { State::Good.words().to_string() } else { state.words().to_string() };
        if state == State::Snug {
            self.told_snug = true;
        }
        self.said = Some((state, now));
        Some(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A grey mat with a white page (with lines of print) at `x0..x1`, `y0..y1`.
    fn scene(x0: u32, y0: u32, x1: u32, y1: u32) -> RgbImage {
        scene_sized(320, 240, x0, y0, x1, y1)
    }

    fn scene_sized(w: u32, h: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                if (y / 6) % 3 == 0 && x % 9 < 6 { Rgb([30, 30, 30]) } else { Rgb([245, 245, 245]) }
            } else {
                Rgb([60, 60, 66])
            }
        })
    }

    fn mv(words: &str, minor: bool) -> State {
        State::Move { words: words.into(), minor }
    }

    #[test]
    fn a_page_in_the_middle_is_good_and_a_bare_mat_is_empty() {
        assert_eq!(State::of(analyse(&scene(70, 40, 250, 200))), State::Good);
        assert_eq!(analyse(&RgbImage::from_pixel(320, 240, Rgb([60, 60, 66]))), View::Empty);
        assert_eq!(State::of(View::Empty), State::NoPage);
        // Nearly filling the view, but all there: fine, with a hint to raise the camera.
        assert_eq!(State::of(analyse(&scene(8, 8, 312, 232))), State::Snug);
    }

    #[test]
    fn a_page_that_runs_off_an_edge_says_which_way_to_move_it() {
        // A page 170 high whose right part is off the picture (90 of its 120 width in view).
        let v = analyse(&scene(230, 35, 320, 205));
        assert!(matches!(v, View::Page { right: true, left: false, .. }), "{v:?}");
        let State::Move { words, minor } = State::of(v) else { panic!("{v:?}") };
        assert_eq!(words, "Move the page to the left.");
        assert!(!minor);
        // Runs off the left.
        assert!(matches!(State::of(analyse(&scene(0, 35, 90, 205))), State::Move { ref words, .. } if words == "Move the page to the right."));
        // Runs off the bottom (towards you): move it away from you.
        assert!(matches!(State::of(analyse(&scene(100, 100, 220, 240))), State::Move { ref words, .. } if words == "Move the page away from you."));
        // Off the top: towards you.
        assert!(matches!(State::of(analyse(&scene(100, 0, 220, 130))), State::Move { ref words, .. } if words == "Move the page towards you."));
        // Off the right and the bottom.
        assert!(matches!(State::of(analyse(&scene(200, 80, 320, 240))), State::Move { ref words, .. } if words == "Move the page to the left and away from you."));
        // Bigger than the view.
        let v = analyse(&scene(0, 0, 320, 240));
        assert!(matches!(State::of(v), State::Move { ref words, .. } if words.contains("bigger")), "{v:?}");
    }

    #[test]
    fn a_page_that_has_lost_only_a_sliver_is_in_view_and_a_little_is_a_little() {
        // 200 wide by 283 high is an A4 page; with 4 rows of it gone off the bottom (1.4%) it is in view.
        let v = analyse(&scene_sized(320, 300, 60, 20, 260, 300));
        assert!(matches!(State::of(v), State::Good | State::Snug), "{v:?}");
        // 283 high, 262 of it in view (7% off): worth a nudge, but a picture is still worth taking.
        let v = analyse(&scene_sized(320, 282, 60, 20, 260, 282));
        let State::Move { words, minor } = State::of(v) else { panic!("{v:?}") };
        assert!(minor && words == "Move the page a little away from you.", "{words} {minor} {v:?}");
        assert!(State::of(v).worth_a_picture());
        // Half gone, or no page: not worth a picture.
        assert!(!mv("x", false).worth_a_picture() && !State::NoPage.worth_a_picture());
    }

    #[test]
    fn missing_part_comes_from_the_page_shape() {
        // A page 200 wide, 283 high would be A4; 255 seen of it: about 10% missing.
        let m = missing_fraction(200.0, 255.0);
        assert!((m - 0.099).abs() < 0.01, "{m}");
        assert!(missing_fraction(200.0, 283.0) < 0.01);
        // Lying down: 283 wide known, 200 of its 200 seen.
        assert!(missing_fraction(283.0, 200.0) < 0.01);
    }

    #[test]
    fn turned_pages_have_words() {
        assert_eq!(State::turn(180), Some(State::Turn("The page looks upside down. Turn it around.".into())));
        assert!(matches!(State::turn(90), Some(State::Turn(t)) if t.contains("clockwise") && !t.contains("anti")));
        assert!(matches!(State::turn(270), Some(State::Turn(t)) if t.contains("anticlockwise")));
        assert_eq!(State::turn(0), None);
    }

    fn run(g: &mut Guide, states: &[(State, usize)]) -> Vec<(f64, String)> {
        let mut said = Vec::new();
        let mut t = 0.0;
        for (s, n) in states {
            for _ in 0..*n {
                if let Some(w) = g.feed(s.clone(), t) {
                    said.push((t, w));
                }
                t += 0.2;
            }
        }
        said
    }

    #[test]
    fn the_guide_waits_for_a_state_to_settle_and_does_not_chatter() {
        let mut g = Guide::new();
        // A page comes into view: said once it has settled; a hand crossing it for half a second says nothing.
        let said = run(&mut g, &[(State::Good, 10), (State::NoPage, 2), (State::Good, 10)]);
        assert_eq!(said.iter().map(|s| s.1.as_str()).collect::<Vec<_>>(), ["Page in view."], "{said:?}");
        // The page looks wrong for a second only (taking the hand away): still nothing.
        let mut g = Guide::new();
        let said = run(&mut g, &[(State::Good, 10), (mv("Move the page to the right.", false), 6), (State::Good, 10)]);
        assert_eq!(said.len(), 1, "{said:?}");
        // The page slides off for good: said once, and again after a while if still so.
        let mut g = Guide::new();
        let said = run(&mut g, &[(State::Good, 10), (mv("Move the page to the left.", false), 60), (State::Good, 10)]);
        let moves = said.iter().filter(|(_, w)| w.starts_with("Move")).count();
        assert!((2..=3).contains(&moves), "said {moves} times in 12 s: {said:?}");
        assert_eq!(said.last().unwrap().1, "Page in view.");
    }

    #[test]
    fn little_room_is_said_once() {
        let mut g = Guide::new();
        let said = run(&mut g, &[(State::Snug, 10), (State::Good, 10), (State::Snug, 10)]);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].1.contains("very little room"));
    }

    #[test]
    fn no_page_at_the_start_is_said_after_a_wait_and_not_again_for_a_while() {
        let mut g = Guide::new();
        let said = run(&mut g, &[(State::NoPage, 100)]);
        // At about 2 s, and again 15 s later, in 20 s.
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].0 >= 1.9 && said[0].0 < 2.6);
        assert_eq!(said[0].1, "I can't see a page.");
    }
}
