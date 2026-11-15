//! Telling someone, as the camera watches, whether their page is in view and
//! which way to move it: "Page in view", "Move the page to the left",
//! "I can't see a page", "The page looks upside down. Turn it around."
//!
//! `analyse` looks at one frame of the camera and says what it sees: nothing
//! that looks like a page, or a page with some of its sides running off the
//! edge of the picture. `Guide` turns what is seen, frame after frame, into the
//! few words worth saying: only once what is seen has stayed the same for a
//! moment (a hand crossing the page is not a page that has gone), only when it
//! changes, and, while a problem is still there, again now and then. The
//! directions are the camera's own: left is the left of what it shows.

use image::RgbImage;

/// What a camera frame shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    /// Nothing that looks like a page.
    Empty,
    /// A page, and which of the picture's edges it runs off.
    Page { left: bool, right: bool, top: bool, bottom: bool },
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
    if crate::image_processing::find_page_corners(&small).is_none() {
        return View::Empty;
    }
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
    View::Page { left, right, top, bottom }
}

/// What to say about a view, if anything is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// No page in view.
    NoPage,
    /// The whole page is in view.
    Good,
    /// The page runs off the picture: what to do about it.
    Move(String),
    /// The page is in view but turned: what to do about it.
    Turn(String),
}

impl State {
    pub(crate) fn of(view: View) -> State {
        let View::Page { left, right, top, bottom } = view else { return State::NoPage };
        // Off both sides at once: no direction helps.
        if (left && right) || (top && bottom) {
            return State::Move("The page is bigger than the camera's view. Use a smaller page, or raise the camera.".to_string());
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
        if parts.is_empty() {
            State::Good
        } else {
            State::Move(format!("Move the page {}.", parts.join(" and ")))
        }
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

    fn words(&self) -> &str {
        match self {
            State::NoPage => "I can't see a page.",
            State::Good => "Page in view.",
            State::Move(t) | State::Turn(t) => t,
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
}

/// How long something must stay the same before it is said.
const SETTLE: f64 = 0.8;
/// How soon a problem that is still there is said again.
const REPEAT_MOVE: f64 = 8.0;
const REPEAT_NO_PAGE: f64 = 15.0;
/// With no page at the start, how long to wait before saying so (the page may be on its way).
const FIRST_NO_PAGE: f64 = 2.0;

impl Guide {
    pub(crate) fn new() -> Self {
        Guide { seen: None, said: None, started: None }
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
        if now - since < SETTLE {
            return None;
        }
        // With no page at the start, give the page time to arrive before saying so.
        if self.said.is_none() && state == State::NoPage && now - started < FIRST_NO_PAGE {
            return None;
        }
        let speak = match &self.said {
            None => true,
            Some((said, _)) if *said != state => true,
            Some((_, at)) => match state {
                State::Good => false,
                State::NoPage => now - at >= REPEAT_NO_PAGE,
                State::Move(_) | State::Turn(_) => now - at >= REPEAT_MOVE,
            },
        };
        if !speak {
            return None;
        }
        self.said = Some((state.clone(), now));
        Some(state.words().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    /// A grey mat with a white page (with lines of print) at `x0..x1`, `y0..y1`.
    fn scene(x0: u32, y0: u32, x1: u32, y1: u32) -> RgbImage {
        RgbImage::from_fn(320, 240, |x, y| {
            if x >= x0 && x < x1 && y >= y0 && y < y1 {
                if (y / 6) % 3 == 0 && x % 9 < 6 { Rgb([30, 30, 30]) } else { Rgb([245, 245, 245]) }
            } else {
                Rgb([60, 60, 66])
            }
        })
    }

    #[test]
    fn a_page_in_the_middle_is_good_and_a_bare_mat_is_empty() {
        assert_eq!(analyse(&scene(60, 30, 260, 210)), View::Page { left: false, right: false, top: false, bottom: false });
        assert_eq!(State::of(analyse(&scene(60, 30, 260, 210))), State::Good);
        assert_eq!(analyse(&RgbImage::from_pixel(320, 240, Rgb([60, 60, 66]))), View::Empty);
        assert_eq!(State::of(View::Empty), State::NoPage);
    }

    #[test]
    fn a_page_running_off_an_edge_says_which_way_to_move_it() {
        // Runs off the right: move it left.
        let v = analyse(&scene(120, 30, 320, 210));
        assert!(matches!(v, View::Page { right: true, left: false, .. }), "{v:?}");
        assert_eq!(State::of(v), State::Move("Move the page to the left.".into()));
        // Runs off the left: move it right.
        let v = analyse(&scene(0, 30, 200, 210));
        assert_eq!(State::of(v), State::Move("Move the page to the right.".into()));
        // Runs off the bottom (towards you): move it away from you.
        let v = analyse(&scene(60, 60, 260, 240));
        assert_eq!(State::of(v), State::Move("Move the page away from you.".into()));
        // Off the right and the bottom.
        let v = analyse(&scene(120, 60, 320, 240));
        assert_eq!(State::of(v), State::Move("Move the page to the left and away from you.".into()));
        // Bigger than the view.
        let v = analyse(&scene(0, 0, 320, 240));
        assert!(matches!(State::of(v), State::Move(t) if t.contains("bigger")));
    }

    #[test]
    fn turned_pages_have_words() {
        assert_eq!(State::turn(180), Some(State::Turn("The page looks upside down. Turn it around.".into())));
        assert!(matches!(State::turn(90), Some(State::Turn(t)) if t.contains("clockwise") && !t.contains("anti")));
        assert!(matches!(State::turn(270), Some(State::Turn(t)) if t.contains("anticlockwise")));
        assert_eq!(State::turn(0), None);
    }

    #[test]
    fn the_guide_waits_for_a_state_to_settle_and_does_not_chatter() {
        let mut g = Guide::new();
        let mut said = Vec::new();
        let mut t = 0.0;
        let feed = |g: &mut Guide, s: State, t: &mut f64, said: &mut Vec<(f64, String)>| {
            if let Some(w) = g.feed(s, *t) {
                said.push((*t, w));
            }
            *t += 0.2;
        };
        // A page comes into view: said once it has settled.
        for _ in 0..10 {
            feed(&mut g, State::Good, &mut t, &mut said);
        }
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].1, "Page in view.");
        // A hand crossing it for half a second says nothing.
        for _ in 0..2 {
            feed(&mut g, State::NoPage, &mut t, &mut said);
        }
        for _ in 0..10 {
            feed(&mut g, State::Good, &mut t, &mut said);
        }
        assert_eq!(said.len(), 1, "{said:?}");
        // The page slides off to the right: said once, and again after a while if still so.
        let slide = State::Move("Move the page to the left.".into());
        for _ in 0..60 {
            feed(&mut g, slide.clone(), &mut t, &mut said);
        }
        let moves = said.iter().filter(|(_, w)| w.starts_with("Move")).count();
        assert!((2..=3).contains(&moves), "said {moves} times in 12 s: {said:?}");
        // Put right: good news once.
        for _ in 0..10 {
            feed(&mut g, State::Good, &mut t, &mut said);
        }
        assert_eq!(said.last().unwrap().1, "Page in view.");
    }

    #[test]
    fn no_page_at_the_start_is_said_after_a_wait_and_not_again_for_a_while() {
        let mut g = Guide::new();
        let mut said = Vec::new();
        for i in 0..100 {
            let t = f64::from(i) * 0.2;
            if let Some(w) = g.feed(State::NoPage, t) {
                said.push((t, w));
            }
        }
        // At about 2 s, and again 15 s later, in 20 s.
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].0 >= 1.9 && said[0].0 < 2.6);
        assert_eq!(said[0].1, "I can't see a page.");
    }
}
