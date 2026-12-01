//! The road: a closed Catmull-Rom spline through a handful of control
//! points, parametrised by arc length so that distances along it are
//! metres.  Port of Drivey.js `roads.js` plus the parts of three.js
//! (`CatmullRomCurve3`, `Curve.getLengths`, `getUtoTmapping`) it relies on.

use std::f64::consts::TAU;

use glam::DVec2;

use crate::math::{fract, lcg, lerp};

/// Number of samples in the arc-length table (three.js `arcLengthDivisions`).
const ARC_DIVISIONS: usize = 200;

/// Control points on a random road (16 wedges of a circle).
const NUM_CONTROL_POINTS: usize = 16;

/// Central-difference step for tangents.
const TANGENT_EPSILON: f64 = 1e-5;

/// A closed centripetal Catmull-Rom spline in the XY plane.
#[derive(Debug, Clone)]
pub struct Road {
    points: Vec<DVec2>,
    /// Cumulative polyline length at `i / ARC_DIVISIONS`, `ARC_DIVISIONS + 1`
    /// entries, first 0.
    arc_lengths: Vec<f64>,
}

impl Road {
    /// A closed spline through `points` (at least 3; fewer give a
    /// degenerate but well-defined curve).
    pub fn new(points: Vec<DVec2>) -> Self {
        let mut road = Road {
            points,
            arc_lengths: Vec::new(),
        };
        road.arc_lengths = road.compute_arc_lengths();
        road
    }

    /// The control points.
    pub fn control_points(&self) -> &[DVec2] {
        &self.points
    }

    /// A copy with every control point scaled by `(x, y)`.
    pub fn scaled(&self, x: f64, y: f64) -> Self {
        Road::new(
            self.points
                .iter()
                .map(|p| DVec2::new(p.x * x, p.y * y))
                .collect(),
        )
    }

    /// Length of the loop in world units (metres).
    pub fn length(&self) -> f64 {
        *self.arc_lengths.last().unwrap_or(&0.0)
    }

    /// Point at loop fraction `t` (any real; wraps), spaced by arc length.
    pub fn point(&self, t: f64) -> DVec2 {
        self.spline_point(self.u_to_t(fract(t)))
    }

    /// Unit tangent at `t`, by central difference.
    pub fn tangent(&self, t: f64) -> DVec2 {
        let d = self.point(t + TANGENT_EPSILON) - self.point(t - TANGENT_EPSILON);
        d.normalize_or(DVec2::X)
    }

    /// Unit normal at `t`: the tangent turned 90° to the left.
    pub fn normal(&self, t: f64) -> DVec2 {
        let t = self.tangent(t);
        DVec2::new(-t.y, t.x)
    }

    /// Sample the road at `resolution` points for nearest-point queries.
    pub fn approximate(&self, resolution: usize) -> Approximation {
        Approximation::new(self, resolution)
    }

    /// Raw spline evaluation at parameter `t ∈ [0, 1]`, before arc-length
    /// reparametrisation.  three.js `CatmullRomCurve3.getPoint`, closed,
    /// `centripetal`.
    fn spline_point(&self, t: f64) -> DVec2 {
        let l = self.points.len();
        if l == 0 {
            return DVec2::ZERO;
        }
        if l == 1 {
            return self.points[0];
        }
        let p = l as f64 * t;
        let int_point = p.floor() as i64;
        let weight = p - int_point as f64;
        let at = |i: i64| self.points[i.rem_euclid(l as i64) as usize];
        let (p0, p1, p2, p3) = (
            at(int_point - 1),
            at(int_point),
            at(int_point + 1),
            at(int_point + 2),
        );
        let pow = 0.25;
        let mut dt0 = p0.distance_squared(p1).powf(pow);
        let mut dt1 = p1.distance_squared(p2).powf(pow);
        let mut dt2 = p2.distance_squared(p3).powf(pow);
        if dt1 < 1e-4 {
            dt1 = 1.0;
        }
        if dt0 < 1e-4 {
            dt0 = dt1;
        }
        if dt2 < 1e-4 {
            dt2 = dt1;
        }
        DVec2::new(
            nonuniform_catmull_rom(p0.x, p1.x, p2.x, p3.x, dt0, dt1, dt2, weight),
            nonuniform_catmull_rom(p0.y, p1.y, p2.y, p3.y, dt0, dt1, dt2, weight),
        )
    }

    fn compute_arc_lengths(&self) -> Vec<f64> {
        let mut lengths = Vec::with_capacity(ARC_DIVISIONS + 1);
        let mut last = self.spline_point(0.0);
        let mut sum = 0.0;
        lengths.push(0.0);
        for p in 1..=ARC_DIVISIONS {
            let current = self.spline_point(p as f64 / ARC_DIVISIONS as f64);
            sum += current.distance(last);
            lengths.push(sum);
            last = current;
        }
        lengths
    }

    /// Arc-length fraction `u ∈ [0, 1]` → spline parameter `t`
    /// (three.js `Curve.getUtoTmapping`).
    fn u_to_t(&self, u: f64) -> f64 {
        let lengths = &self.arc_lengths;
        let il = lengths.len();
        if il < 2 {
            return u;
        }
        let target = u * lengths[il - 1];
        let i = lengths.partition_point(|&l| l < target);
        if i < il && lengths[i] == target {
            return i as f64 / (il - 1) as f64;
        }
        let i = i.saturating_sub(1).min(il - 2);
        let before = lengths[i];
        let after = lengths[i + 1];
        let segment = after - before;
        let fraction = if segment > 0.0 {
            (target - before) / segment
        } else {
            0.0
        };
        (i as f64 + fraction) / (il - 1) as f64
    }
}

/// three.js `CubicPoly.initNonuniformCatmullRom` + `calc`.
#[allow(clippy::too_many_arguments)]
fn nonuniform_catmull_rom(
    x0: f64,
    x1: f64,
    x2: f64,
    x3: f64,
    dt0: f64,
    dt1: f64,
    dt2: f64,
    t: f64,
) -> f64 {
    let mut t1 = (x1 - x0) / dt0 - (x2 - x0) / (dt0 + dt1) + (x2 - x1) / dt1;
    let mut t2 = (x2 - x1) / dt1 - (x3 - x1) / (dt1 + dt2) + (x3 - x2) / dt2;
    t1 *= dt1;
    t2 *= dt1;
    let c0 = x1;
    let c1 = t1;
    let c2 = -3.0 * x1 + 3.0 * x2 - 2.0 * t1 - t2;
    let c3 = 2.0 * x1 - 2.0 * x2 + t1 + t2;
    c0 + c1 * t + c2 * t * t + c3 * t * t * t
}

/// The road sampled at even loop fractions, for nearest-point queries,
/// with a grid over the samples so a query costs a few cells rather than
/// a pass over all of them (Drivey.js' TODO: "this is slow").
#[derive(Debug, Clone)]
pub struct Approximation {
    points: Vec<DVec2>,
    /// Sample indices per cell, row-major over `columns × rows`.
    cells: Vec<Vec<u32>>,
    origin: DVec2,
    cell: f64,
    columns: usize,
    rows: usize,
}

/// Grid cell size, metres: about the autopilot's look-ahead, so a query
/// near the road rarely needs more than the neighbouring ring.
const CELL: f64 = 25.0;

impl Approximation {
    fn new(road: &Road, resolution: usize) -> Self {
        let resolution = resolution.max(1);
        let points: Vec<DVec2> = (0..resolution)
            .map(|i| road.point(i as f64 / resolution as f64))
            .collect();
        let min = points.iter().copied().fold(DVec2::INFINITY, DVec2::min);
        let max = points.iter().copied().fold(DVec2::NEG_INFINITY, DVec2::max);
        let (min, max) = if min.x.is_finite() {
            (min, max)
        } else {
            (DVec2::ZERO, DVec2::ZERO)
        };
        let columns = ((max.x - min.x) / CELL).floor() as usize + 1;
        let rows = ((max.y - min.y) / CELL).floor() as usize + 1;
        let mut cells = vec![Vec::new(); columns * rows];
        for (i, p) in points.iter().enumerate() {
            let (c, r) = (
                ((p.x - min.x) / CELL) as usize,
                ((p.y - min.y) / CELL) as usize,
            );
            cells[r * columns + c].push(i as u32);
        }
        Approximation {
            points,
            cells,
            origin: min,
            cell: CELL,
            columns,
            rows,
        }
    }

    /// Loop fraction of the sample nearest to `to`.
    pub fn nearest(&self, to: DVec2) -> f64 {
        let n = self.points.len();
        // The cell the point falls in (clamped onto the grid), then rings
        // of cells outward until a ring lies entirely farther than the best
        // sample found.
        let col = ((to.x - self.origin.x) / self.cell).floor();
        let row = ((to.y - self.origin.y) / self.cell).floor();
        let col = col.clamp(0.0, (self.columns - 1) as f64) as i64;
        let row = row.clamp(0.0, (self.rows - 1) as f64) as i64;
        // Distance from `to` to the nearest edge of its (clamped) cell:
        // samples in ring k are at least `k·cell − overshoot` away.
        let overshoot = {
            let cx = self.origin.x + col as f64 * self.cell;
            let cy = self.origin.y + row as f64 * self.cell;
            let dx = (cx - to.x).max(to.x - (cx + self.cell)).max(0.0);
            let dy = (cy - to.y).max(to.y - (cy + self.cell)).max(0.0);
            (dx * dx + dy * dy).sqrt()
        };
        let mut best = (f64::INFINITY, 0usize);
        let max_ring = self.columns.max(self.rows) as i64;
        for ring in 0..=max_ring {
            let bound = (ring as f64 - 1.0) * self.cell - overshoot;
            if bound > 0.0 && bound * bound > best.0 {
                break;
            }
            for r in (row - ring)..=(row + ring) {
                if r < 0 || r >= self.rows as i64 {
                    continue;
                }
                for c in (col - ring)..=(col + ring) {
                    if c < 0 || c >= self.columns as i64 {
                        continue;
                    }
                    let on_ring = (r - row).abs() == ring || (c - col).abs() == ring;
                    if !on_ring {
                        continue;
                    }
                    for &i in &self.cells[r as usize * self.columns + c as usize] {
                        let d = self.points[i as usize].distance_squared(to);
                        if d < best.0 {
                            best = (d, i as usize);
                        }
                    }
                }
            }
        }
        best.1 as f64 / n as f64
    }

    /// Number of samples.
    pub fn resolution(&self) -> usize {
        self.points.len()
    }
}

/// How a level file describes a road (`<road>` or the `<drivey>` root).
#[derive(Debug, Clone, PartialEq)]
pub struct RoadSpec {
    /// Another road this one is a scaled copy of, by id.
    pub basis: Option<String>,
    /// 0 = circle, 1 = fully random radii.
    pub windiness: f64,
    /// Scale applied to the control points (or to the basis road).
    pub scale: DVec2,
    /// Seed for the control-point LCG; `None` = from the clock.
    pub seed: Option<u32>,
    /// Explicit control points as a flat `x, y, x, y…` list (6+ numbers);
    /// otherwise random.
    pub spline_points: Vec<f64>,
    /// Target loop length in metres (random roads are rescaled to it).
    pub length: f64,
}

impl Default for RoadSpec {
    fn default() -> Self {
        RoadSpec {
            basis: None,
            windiness: 0.0,
            scale: DVec2::ONE,
            seed: None,
            spline_points: Vec::new(),
            length: 1000.0,
        }
    }
}

impl RoadSpec {
    /// Build the road.  `basis` must be given when `self.basis` is set;
    /// `clock_seed` stands in for `Date.now()` when the spec has no seed.
    pub fn build(&self, basis: Option<&Road>, clock_seed: u32) -> Road {
        if let Some(basis) = basis {
            return basis.scaled(self.scale.x, self.scale.y);
        }
        let points = explicit_control_points(&self.spline_points).unwrap_or_else(|| {
            random_control_points(self.seed.unwrap_or(clock_seed), self.windiness, self.scale)
        });
        let road = Road::new(points);
        let k = self.length / road.length();
        road.scaled(k, k)
    }
}

fn explicit_control_points(spline_points: &[f64]) -> Option<Vec<DVec2>> {
    if spline_points.len() < 6 {
        return None;
    }
    Some(
        spline_points
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| DVec2::new(c[0], c[1]))
            .collect(),
    )
}

/// Drivey.js `makeRandomControlPoints`: 16 wedges, radii from the LCG,
/// recentred, squared up, scaled.
fn random_control_points(seed: u32, windiness: f64, scale: DVec2) -> Vec<DVec2> {
    let mut value = lcg(seed);
    let mut points: Vec<DVec2> = (0..NUM_CONTROL_POINTS)
        .map(|i| {
            let theta = i as f64 / NUM_CONTROL_POINTS as f64 * TAU;
            let random = f64::from(value) / 4_294_967_296.0;
            value = lcg(value);
            DVec2::new(-theta.cos(), theta.sin()) * lerp(1.0, random, windiness)
        })
        .collect();
    let min = points.iter().copied().fold(DVec2::INFINITY, DVec2::min);
    let max = points.iter().copied().fold(DVec2::NEG_INFINITY, DVec2::max);
    let center = (max + min) * 0.5;
    let aspect = DVec2::new(1.0, (max.y - min.y) / (max.x - min.x));
    for p in &mut points {
        *p = (*p - center) * aspect * scale;
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle_points(n: usize, r: f64) -> Vec<DVec2> {
        (0..n)
            .map(|i| {
                let a = i as f64 / n as f64 * TAU;
                DVec2::new(r * a.cos(), r * a.sin())
            })
            .collect()
    }

    #[test]
    fn a_circle_has_the_circle_length_and_radius() {
        let road = Road::new(circle_points(16, 100.0));
        assert!(
            (road.length() - TAU * 100.0).abs() < 1.0,
            "{}",
            road.length()
        );
        for i in 0..50 {
            let p = road.point(i as f64 / 50.0);
            assert!((p.length() - 100.0).abs() < 0.5, "{p:?}");
        }
    }

    #[test]
    fn arc_length_parametrisation() {
        // Unevenly spaced control points.
        let mut pts = circle_points(16, 100.0);
        pts.truncate(12);
        let road = Road::new(pts);
        // At the table nodes the mapping is exact: the arc fraction of node
        // i maps back to spline parameter i/200 …
        let total = road.length();
        for i in [0, 1, 57, 199, 200] {
            let u = road.arc_lengths[i] / total;
            let t = i as f64 / ARC_DIVISIONS as f64;
            assert!(road.point(u).distance(road.spline_point(t)) < 1e-9, "{i}");
        }
        // … and in between it interpolates monotonically.
        let mut last = road.u_to_t(0.0);
        for i in 1..=1000 {
            let t = road.u_to_t(i as f64 / 1000.0);
            assert!(t > last, "{i}");
            last = t;
        }
        // Equal t steps give roughly equal distances (three.js' linear
        // interpolation between 200 samples: within a quarter).
        let rnd = RoadSpec {
            windiness: 0.5,
            length: 5000.0,
            ..RoadSpec::default()
        }
        .build(None, 3);
        let step = 1.0 / 100.0;
        let d: Vec<f64> = (0..100)
            .map(|i| {
                rnd.point(i as f64 * step)
                    .distance(rnd.point((i + 1) as f64 * step))
            })
            .collect();
        let (lo, hi) = d.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), &x| {
            (lo.min(x), hi.max(x))
        });
        assert!(hi / lo < 1.25, "{lo} {hi}");
        assert!(
            (lo - 50.0).abs() < 10.0 && (hi - 50.0).abs() < 10.0,
            "{lo} {hi}"
        );
    }

    #[test]
    fn tangent_and_normal_are_perpendicular_unit_vectors() {
        let road = RoadSpec {
            windiness: 0.5,
            ..RoadSpec::default()
        }
        .build(None, 7);
        for i in 0..20 {
            let t = i as f64 / 20.0;
            let tan = road.tangent(t);
            let nor = road.normal(t);
            assert!((tan.length() - 1.0).abs() < 1e-9);
            assert!(tan.dot(nor).abs() < 1e-9);
        }
    }

    #[test]
    fn random_road_is_rescaled_to_the_requested_length() {
        let spec = RoadSpec {
            windiness: 0.3,
            length: 7000.0,
            ..RoadSpec::default()
        };
        let road = spec.build(None, 12345);
        assert!((road.length() - 7000.0).abs() < 1e-6 * 7000.0);
        let again = spec.build(None, 12345);
        assert_eq!(road.control_points(), again.control_points());
        let other = spec.build(None, 54321);
        assert_ne!(road.control_points(), other.control_points());
    }

    #[test]
    fn basis_roads_are_scaled_copies() {
        let main = RoadSpec::default().build(None, 1);
        let wide = RoadSpec {
            basis: Some("mainRoad".into()),
            scale: DVec2::new(2.0, 1.0),
            ..RoadSpec::default()
        }
        .build(Some(&main), 1);
        let a = main.control_points()[3];
        let b = wide.control_points()[3];
        assert!((b.x - 2.0 * a.x).abs() < 1e-9 && (b.y - a.y).abs() < 1e-9);
    }

    #[test]
    fn approximation_finds_the_nearest_fraction() {
        let road = Road::new(circle_points(16, 100.0));
        let approx = road.approximate(1000);
        let target = road.point(0.37);
        let t = approx.nearest(target * 1.1);
        assert!((t - 0.37).abs() < 0.002, "{t}");
    }

    #[test]
    fn grid_nearest_matches_brute_force() {
        let road = RoadSpec {
            windiness: 0.5,
            length: 7000.0,
            ..RoadSpec::default()
        }
        .build(None, 11);
        let approx = road.approximate(10_000);
        let brute = |to: DVec2| {
            let mut best = (f64::INFINITY, 0usize);
            for (i, p) in approx.points.iter().enumerate() {
                let d = p.distance_squared(to);
                if d < best.0 {
                    best = (d, i);
                }
            }
            best.1 as f64 / approx.points.len() as f64
        };
        let mut rng = fastrand::Rng::with_seed(3);
        // Points near the road, far from it, and outside the grid.
        for i in 0..2000 {
            let t = rng.f64();
            let spread = if i % 3 == 0 { 3000.0 } else { 40.0 };
            let to = road.point(t) + DVec2::new(rng.f64() - 0.5, rng.f64() - 0.5) * spread;
            let (a, b) = (approx.nearest(to), brute(to));
            let da = approx.points[(a * 10_000.0).round() as usize % 10_000].distance(to);
            let db = approx.points[(b * 10_000.0).round() as usize % 10_000].distance(to);
            assert!(
                (da - db).abs() < 1e-9,
                "{to}: grid {a} ({da}) vs brute {b} ({db})"
            );
        }
    }
}
