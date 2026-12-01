//! Polygons along the road: offset polylines, circles and squares.  Port of
//! Drivey.js `paths.js`.  A [`Polygon`] is a closed ring of points (the last
//! point joins back to the first); orientation is whatever the construction
//! gives, the tessellator does not care.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::math::{diff_angle, fract};
use crate::road::Road;

/// A closed ring of points: x and y in the plane, z the base height of
/// each point (0 for flat things; a road's elevation profile lifts them).
pub type Polygon = Vec<DVec3>;

/// A flat polygon from plane points.
pub fn flat(points: impl IntoIterator<Item = DVec2>) -> Polygon {
    points.into_iter().map(|p| p.extend(0.0)).collect()
}

/// Adaptive sampling stops splitting when neighbours are closer than this
/// (squared distance, world units) …
const MAX_ALLOWED_DISTANCE_SQUARED: f64 = 50.0;
/// … and their tangents differ by less than this (1°).
const MAX_ALLOWED_DIFFERENCE_ANGLE: f64 = TAU / 360.0;
/// Refinement passes.
const MAX_ITERATIONS: usize = 10;

/// A circle of `radius` around `center`, `max(10, ceil(5·√r))` points,
/// counter-clockwise unless `clockwise`.
pub fn circle(center: DVec2, radius: f64, clockwise: bool) -> Polygon {
    let n = ((5.0 * radius.sqrt()).ceil() as usize).max(10);
    let mut points: Vec<DVec2> = (0..n)
        .map(|i| {
            let a = i as f64 / n as f64 * TAU;
            center + DVec2::new(a.cos(), a.sin()) * radius
        })
        .collect();
    if clockwise {
        points.reverse();
    }
    flat(points)
}

/// An axis-aligned square of side `width` around `center`.
pub fn square(center: DVec2, width: f64) -> Polygon {
    let h = width / 2.0;
    flat([
        center + DVec2::new(-h, -h),
        center + DVec2::new(h, -h),
        center + DVec2::new(h, h),
        center + DVec2::new(-h, h),
    ])
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub(crate) t: f64,
    pub(crate) pos: DVec2,
    pub(crate) angle: f64,
}

pub(crate) fn offset_sample(road: &Road, t: f64, offset: f64) -> Sample {
    let ft = fract(t);
    let tangent = road.tangent(ft);
    Sample {
        t,
        pos: DVec2::new(-tangent.y, tangent.x) * offset + road.point(ft),
        angle: tangent.y.atan2(tangent.x),
    }
}

/// Points along `road` at lateral `offset` (positive = left of travel),
/// from loop fraction `start` to `end` (wrapping when `end <= start`).
/// With `spacing > 0` the samples are evenly spaced by that fraction;
/// otherwise the curve is refined adaptively until neighbours are close
/// and nearly parallel.
pub fn offset_points(road: &Road, offset: f64, start: f64, end: f64, spacing: f64) -> Vec<DVec2> {
    offset_points_t(road, offset, start, end, spacing)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

/// [`offset_points`] with each point's loop fraction (unwrapped: it may
/// exceed 1 past the loop's end).
pub fn offset_points_t(
    road: &Road,
    offset: f64,
    start: f64,
    end: f64,
    spacing: f64,
) -> Vec<(DVec2, f64)> {
    let start = fract(start);
    let mut end = fract(end);
    if end <= start {
        end += 1.0;
    }

    let first = offset_sample(road, start, offset);
    let last = offset_sample(road, end, offset);

    let point = |s: &Sample| (s.pos, s.t);
    if spacing > 0.0 {
        let num_points = ((end - start) / spacing).ceil().max(1.0) as usize;
        let mut points = Vec::with_capacity(num_points + 1);
        points.push(point(&first));
        points.extend(
            (1..num_points)
                .map(|i| point(&offset_sample(road, start + i as f64 * spacing, offset))),
        );
        points.push(point(&last));
        return points;
    }

    let mut samples = vec![
        first,
        offset_sample(road, (start + end) / 2.0, offset),
        last,
    ];
    for _ in 0..MAX_ITERATIONS {
        let mut refined = Vec::with_capacity(samples.len() * 2);
        let mut added = 0;
        for (i, sample) in samples.iter().enumerate() {
            refined.push(*sample);
            if let Some(next) = samples.get(i + 1)
                && fract(sample.t) != fract(next.t)
            {
                let too_far_apart =
                    sample.pos.distance_squared(next.pos) > MAX_ALLOWED_DISTANCE_SQUARED;
                let too_pointy =
                    diff_angle(sample.angle, next.angle).abs() > MAX_ALLOWED_DIFFERENCE_ANGLE;
                if too_far_apart || too_pointy {
                    refined.push(offset_sample(road, (sample.t + next.t) / 2.0, offset));
                    added += 1;
                }
            }
        }
        samples = refined;
        if added == 0 {
            break;
        }
    }
    samples.iter().map(point).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::RoadSpec;

    fn road() -> Road {
        RoadSpec {
            windiness: 0.3,
            length: 2000.0,
            ..RoadSpec::default()
        }
        .build(None, 42)
    }

    #[test]
    fn circle_point_count_and_orientation() {
        let c = circle(DVec2::ZERO, 1.0, false);
        assert_eq!(c.len(), 10);
        assert!(c.iter().all(|p| p.z == 0.0));
        let big = circle(DVec2::ZERO, 100.0, true);
        assert_eq!(big.len(), 50);
        // Clockwise: signed area negative.
        let area: f64 = big
            .iter()
            .zip(big.iter().cycle().skip(1))
            .map(|(a, b)| a.x * b.y - b.x * a.y)
            .sum();
        assert!(area < 0.0);
    }

    #[test]
    fn even_spacing_gives_the_requested_count() {
        let road = road();
        let pts = offset_points(&road, 0.0, 0.0, 0.5, 0.1);
        assert_eq!(pts.len(), 6);
        // Wrapping segment: end <= start means the rest of the loop.
        let wrapped = offset_points(&road, 0.0, 0.75, 0.25, 0.25);
        assert_eq!(wrapped.len(), 3);
    }

    #[test]
    fn adaptive_sampling_is_fine_enough() {
        let road = road();
        let pts = offset_points(&road, 2.0, 0.0, 1.0, 0.0);
        assert!(pts.len() > 100, "{}", pts.len());
        let with_t = offset_points_t(&road, 2.0, 0.9, 0.1, 0.0);
        assert!(with_t.windows(2).all(|w| w[0].1 < w[1].1));
        assert!(
            (with_t[0].1 - 0.9).abs() < 1e-12 && (with_t.last().unwrap().1 - 1.1).abs() < 1e-12
        );
        for w in pts.windows(2) {
            assert!(w[0].distance(w[1]) < 50f64.sqrt() + 1e-9);
        }
        // Offset points are offset: never on the road itself.
        for (i, p) in pts.iter().enumerate().step_by(37) {
            let t = i as f64 / pts.len() as f64;
            assert!(p.distance(road.point(t)) > 1.0);
        }
    }
}
