//! When to fill a gap between frames with one extrapolated from motion.

const MIN_PLAUSIBLE_INTERVAL_MS: f64 = 4.0;
const MAX_INTERVAL_MS: f64 = 35.0;
const AVERAGE_WEIGHT: f64 = 0.2;
const MIN_STEP: f64 = 0.1;
/// Beyond this the step grows ever slower, by at most `SOFT_EXTRA`.
const MAX_STEP: f64 = 2.0;
const SOFT_EXTRA: f64 = 1.5;
const SOFT_DECAY: f64 = 5.0;
/// Extrapolated frames in a row before the picture simply holds.
pub const MAX_CONSECUTIVE: i32 = 25;

/// Folds one measured frame interval into the running average.
pub fn update_interval(average_ms: f64, interval_ms: f64) -> f64 {
    if interval_ms < MIN_PLAUSIBLE_INTERVAL_MS {
        average_ms
    } else if average_ms <= 0.0 {
        interval_ms
    } else {
        average_ms + AVERAGE_WEIGHT * (interval_ms.min(MAX_INTERVAL_MS) - average_ms)
    }
}

/// How far to extrapolate, in frame intervals, or `None` to hold the picture.
pub fn conceal(elapsed_ms: f64, expected_ms: f64, consecutive: i32) -> Option<f32> {
    if expected_ms <= 0.0 || elapsed_ms <= 0.0 || consecutive >= MAX_CONSECUTIVE {
        return None;
    }
    let raw = elapsed_ms / expected_ms + 0.5;
    let step = if raw > MAX_STEP { MAX_STEP + SOFT_EXTRA * (1.0 - (-(raw - MAX_STEP) / SOFT_DECAY).exp()) } else { raw };
    Some(step.max(MIN_STEP) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_plausible_interval_seeds_the_average() {
        assert_eq!(update_interval(0.0, 16.6), 16.6);
        assert_eq!(update_interval(-1.0, 16.6), 16.6);
        assert_eq!(update_interval(0.0, MIN_PLAUSIBLE_INTERVAL_MS), MIN_PLAUSIBLE_INTERVAL_MS);
        for burst in [0.0, -5.0, 3.0] {
            assert_eq!(update_interval(16.6, burst), 16.6);
        }
    }

    #[test]
    fn the_average_converges_and_resists_a_stall() {
        let average = (0..50).fold(16.6, |a, _| update_interval(a, 33.3));
        assert!((32.0..=33.3).contains(&average));
        let after_stall = update_interval(16.6, 200.0);
        assert!(after_stall > 16.6 && after_stall <= 16.6 + AVERAGE_WEIGHT * (MAX_INTERVAL_MS - 16.6) + 1e-9);
    }

    #[test]
    fn conceals_within_limits() {
        assert_eq!(conceal(100.0, 0.0, 0), None);
        assert_eq!(conceal(0.0, 16.6, 0), None);
        assert_eq!(conceal(16.6, 16.6, MAX_CONSECUTIVE), None);
        assert!(conceal(16.6, 16.6, MAX_CONSECUTIVE - 1).is_some());
    }

    #[test]
    fn a_longer_gap_never_steps_less_far() {
        let steps: Vec<f32> = [22.0, 25.0, 30.0, 40.0, 60.0, 100.0, 200.0, 5000.0].iter().map(|ms| conceal(*ms, 16.6, 0).unwrap()).collect();
        assert!(steps.is_sorted());
        assert!(f64::from(steps[steps.len() - 1]) <= MAX_STEP + SOFT_EXTRA);
    }
}
