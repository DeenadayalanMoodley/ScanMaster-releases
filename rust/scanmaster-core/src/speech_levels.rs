//! The scale of the speech rate and pitch settings.
//!
//! They used to be whole steps from -10 to 10, so on a slider every arrow press moved 5 % of the way. They are now
//! in *units*: five to a step, from -50 to 50, so a slider has a hundred places and an arrow moves 1 %. A shortcut
//! that used to move a step still moves five units, 5 %. SAPI itself only takes whole steps, so it is given the
//! nearest one; every other engine follows the units.

/// Units in one old step (and so in the 5 % a shortcut moves).
pub const UNITS_PER_STEP: i32 = 5;
/// The limit of a rate or pitch setting, either way.
pub const MAX_UNITS: i32 = 50;

/// `units` within the limits.
pub fn clamp(units: i32) -> i32 {
    units.clamp(-MAX_UNITS, MAX_UNITS)
}

/// A setting that was saved in whole steps (-10..10) in units.
pub fn from_steps(steps: i32) -> i32 {
    clamp(steps.saturating_mul(UNITS_PER_STEP))
}

/// `units` in (fractional) steps, the scale the formulas of the engines are written in.
pub fn steps(units: i32) -> f64 {
    clamp(units) as f64 / UNITS_PER_STEP as f64
}

/// The whole step nearest to `units`, for SAPI (-10..10).
pub fn nearest_step(units: i32) -> i32 {
    (steps(units).round() as i32).clamp(-10, 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_and_steps_agree() {
        assert_eq!(from_steps(2), 10);
        assert_eq!(from_steps(-10), -50);
        assert_eq!(from_steps(99), 50);
        assert_eq!(steps(10), 2.0);
        assert_eq!(steps(1), 0.2);
        assert_eq!(steps(500), 10.0);
        assert_eq!(clamp(-80), -50);
    }

    #[test]
    fn sapi_gets_the_nearest_whole_step() {
        assert_eq!(nearest_step(0), 0);
        assert_eq!(nearest_step(2), 0);
        assert_eq!(nearest_step(3), 1);
        assert_eq!(nearest_step(-3), -1);
        assert_eq!(nearest_step(50), 10);
        assert_eq!(nearest_step(-50), -10);
    }
}
