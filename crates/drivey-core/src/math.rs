//! Small numeric helpers shared by the road, the paths and the car, ported
//! from Drivey.js `math.js`.

use std::f64::consts::{PI, TAU};

/// Fractional part in `[0, 1)`, also for negative numbers (`fract(-0.25)`
/// is `0.75`).
pub fn fract(n: f64) -> f64 {
    ((n % 1.0) + 1.0) % 1.0
}

/// Linear interpolation: `from` at 0, `to` at 1.
pub fn lerp(from: f64, to: f64, amount: f64) -> f64 {
    from * (1.0 - amount) + to * amount
}

/// The signed difference `a - b` between two angles, wrapped to `(-π, π]`.
///
/// Drivey.js has a `modDiffAngle` whose intermediate `modAngle` mirrors
/// negative angles; this is the plain, correct version (see HANDOFF §2.3).
pub fn diff_angle(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % TAU;
    if d > PI {
        d -= TAU;
    }
    if d <= -PI {
        d += TAU;
    }
    d
}

/// The 32-bit linear congruential generator Drivey uses for road control
/// points: `x = x · 1664525 + 1013904223 mod 2^32`.
pub fn lcg(seed: u32) -> u32 {
    seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

/// `x`, or `default` when `x` is NaN.
pub fn sanitize(x: f64, default: f64) -> f64 {
    if x.is_nan() { default } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fract_wraps_negative() {
        assert_eq!(fract(1.25), 0.25);
        assert!((fract(-0.25) - 0.75).abs() < 1e-12);
        assert_eq!(fract(3.0), 0.0);
    }

    #[test]
    fn diff_angle_wraps() {
        assert!((diff_angle(0.1, -0.1) - 0.2).abs() < 1e-12);
        assert!((diff_angle(-PI + 0.1, PI - 0.1) - 0.2).abs() < 1e-12);
        assert!((diff_angle(PI - 0.1, -PI + 0.1) + 0.2).abs() < 1e-12);
    }

    #[test]
    fn lcg_matches_the_javascript() {
        // (0 * 1664525 + 1013904223) mod 2^32
        assert_eq!(lcg(0), 1_013_904_223);
        // Wraps instead of overflowing.
        assert_eq!(
            lcg(u32::MAX),
            (u64::from(u32::MAX) * 1_664_525 + 1_013_904_223) as u32
        );
    }
}
