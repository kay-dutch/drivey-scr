//! The dashboard in the driver's view: a backing plate, a speedometer and
//! a tachometer with needles, and a steering wheel that turns with the
//! steering.  Port of Drivey.js `Dashboard.js` (and the dashboard bits of
//! `Drivey.update`).
//!
//! The geometry is built in Drivey's dashboard units and placed in camera
//! space by [`Dashboard::matrices`]: Drivey scales the whole thing by
//! `(0.0018, 0.0018, 0.001)` and hangs it 0.1 m in front of the camera.

use std::f64::consts::{PI, TAU};

use glam::{DMat4, DVec2, DVec3};

use crate::car::{Car, DrivingSide};
use crate::math::lerp;
use crate::mesh::{MeshData, Shading, extrude};
use crate::paths::{Polygon, circle, flat as flat_polygon, offset_points};
use crate::road::Road;

const WHEEL_SCALE: f64 = 5.0;
const GAUGE_SCALE: f64 = 5.0;
const GAUGE_MIN_ANGLE: f64 = PI * (1.0 + 0.8);
const GAUGE_MAX_ANGLE: f64 = PI * (1.0 - 0.8);

/// The six parts, in draw order.
pub const PARTS: usize = 6;

/// The dashboard's meshes: `[backing, speed gauge, speed needle, tach
/// gauge, tach needle, wheel]`, in dashboard units.
#[derive(Debug, Clone)]
pub struct DashboardModel {
    /// One mesh per part.
    pub parts: [MeshData; PARTS],
}

/// A closed path as a polygon: polygons as they are, splines through
/// their control points sampled finely.
fn sampled(points: &[DVec2]) -> Polygon {
    flat_polygon(offset_points(
        &Road::new(points.to_vec()),
        0.0,
        0.0,
        1.0,
        0.0,
    ))
}

/// `expandShapePath`: every loop pushed sideways by `offset` (to the left
/// of its direction, which for Drivey's clockwise outlines is outward).
fn expanded(loops: &[Vec<DVec2>], offset: f64) -> Vec<Polygon> {
    loops
        .iter()
        .map(|pts| {
            flat_polygon(offset_points(
                &Road::new(pts.clone()),
                offset,
                0.0,
                1.0,
                0.0,
            ))
        })
        .collect()
}

fn flat(groups: &[Vec<Polygon>], shade: f64) -> MeshData {
    extrude(
        groups,
        0.0,
        Shading {
            shade,
            alpha: 1.0,
            fade: 0.0,
            paint: None,
        },
    )
}

/// `makeDashboardElement`: an outline (shade 0.2, a little behind) and a
/// fill (shade 0), or just a fill of shade 0.2 when there is no stroke.
fn element(loops: &[Vec<DVec2>], stroke_width: f64, spline: bool) -> MeshData {
    let as_polygons = |ls: &[Vec<DVec2>]| -> Vec<Polygon> {
        if spline {
            ls.iter().map(|l| sampled(l)).collect()
        } else {
            ls.iter().map(|l| flat_polygon(l.iter().copied())).collect()
        }
    };
    if stroke_width == 0.0 {
        return flat(&[as_polygons(loops)], 0.2);
    }
    let mut mesh = flat(&[expanded(loops, 1.0 + stroke_width)], 0.2);
    mesh.transform(DVec3::ONE, -0.1);
    mesh.append(flat(&[expanded(loops, 1.0)], 0.0));
    mesh
}

fn backing() -> MeshData {
    let pts = vec![
        DVec2::new(-200.0, -40.0),
        DVec2::new(-200.0, 40.0),
        DVec2::new(200.0, 40.0),
        DVec2::new(200.0, -40.0),
    ];
    element(&[pts], 2.0, true)
}

fn gauge() -> MeshData {
    let outer = 20.0 * GAUGE_SCALE;
    let inner = outer - GAUGE_SCALE;
    let dash_end = inner - 2.0 * GAUGE_SCALE;
    let nudge = PI * 0.0075;
    let mut loops: Vec<Vec<DVec2>> = vec![
        circle(DVec2::ZERO, outer, true)
            .iter()
            .map(|p| p.truncate())
            .collect(),
        circle(DVec2::ZERO, inner, false)
            .iter()
            .map(|p| p.truncate())
            .collect(),
    ];
    for index in 0..10 {
        let angle = TAU * (index as f64 + 0.5) / 10.0;
        let at = |a: f64, r: f64| DVec2::new(a.cos() * r, a.sin() * r);
        loops.push(vec![
            at(angle - nudge, outer),
            at(angle - nudge, dash_end),
            at(angle + nudge, dash_end),
            at(angle + nudge, outer),
        ]);
    }
    element(&loops, 0.0, false)
}

fn needle() -> MeshData {
    let scale = 40.0;
    element(
        &[vec![
            DVec2::new(-0.02 * scale, 0.1 * scale),
            DVec2::new(-0.005 * scale, -0.4 * scale),
            DVec2::new(0.005 * scale, -0.4 * scale),
            DVec2::new(0.02 * scale, 0.1 * scale),
        ]],
        0.0,
        false,
    )
}

fn steering_wheel() -> MeshData {
    let scale = 148.0 * WHEEL_SCALE;
    let rim: Vec<DVec2> = circle(DVec2::ZERO, scale * 0.5, true)
        .iter()
        .map(|p| p.truncate())
        .collect();
    let num_bumps = 60;
    let top_gap = 3;
    let bottom_gap = 1;
    let num_top = num_bumps / 2 - 2 * top_gap + 1;
    let num_bottom = num_bumps / 2 - 2 * bottom_gap + 1;
    let bump = |index: usize, angle: f64| {
        let r = if index % 2 == 1 { 0.42 } else { 0.435 } * scale;
        DVec2::new(angle.cos() * r, angle.sin() * r)
    };
    let upper: Vec<DVec2> = (0..num_top)
        .map(|i| bump(i, TAU * (i + top_gap) as f64 / num_bumps as f64 + PI))
        .collect();
    let mut lower: Vec<DVec2> = (0..num_bottom)
        .map(|i| bump(i, TAU * (i + bottom_gap) as f64 / num_bumps as f64))
        .collect();
    lower.extend([
        DVec2::new(scale * -0.25, scale * 0.085),
        DVec2::new(scale * -0.125, scale * 0.235),
        DVec2::new(scale * 0.125, scale * 0.235),
        DVec2::new(scale * 0.25, scale * 0.085),
    ]);
    // The rim is already a dense polygon; the bump loops are splines.
    let loops = vec![
        rim,
        sampled(&upper).iter().map(|p| p.truncate()).collect(),
        sampled(&lower).iter().map(|p| p.truncate()).collect(),
    ];
    element(&loops, 2.0 * WHEEL_SCALE, false)
}

impl DashboardModel {
    /// Build the meshes.
    pub fn new() -> DashboardModel {
        DashboardModel {
            parts: [
                backing(),
                gauge(),
                needle(),
                gauge(),
                needle(),
                steering_wheel(),
            ],
        }
    }
}

impl Default for DashboardModel {
    fn default() -> Self {
        Self::new()
    }
}

/// The dashboard's moving state.
#[derive(Debug, Clone, PartialEq)]
pub struct Dashboard {
    /// Speedometer reading, 0..1.
    pub speed: f64,
    /// Tachometer reading, 0..1.
    pub tach: f64,
    gear: u32,
    wheel_rotation: f64,
    backing_x: f64,
    wheel_x: f64,
    speed_x: f64,
    tach_x: f64,
    speed_needle: f64,
    tach_needle: f64,
}

impl Default for Dashboard {
    fn default() -> Self {
        Dashboard::new(DrivingSide::Right)
    }
}

impl Dashboard {
    /// A dashboard at rest, laid out for `side`.
    pub fn new(side: DrivingSide) -> Dashboard {
        let s = side.sign();
        let gauges = [25.0 * s, 70.0 * s];
        let mut d = Dashboard {
            speed: 1.0,
            tach: 1.0,
            gear: 1,
            wheel_rotation: PI,
            backing_x: 50.0 * s,
            wheel_x: 50.0 * s,
            speed_x: gauges[0].max(gauges[1]),
            tach_x: gauges[0].min(gauges[1]),
            speed_needle: PI * 1.5,
            tach_needle: PI * 1.5,
        };
        d.update(side);
        d
    }

    /// Read the car's speed and steering (Drivey's `update`), once a frame.
    pub fn observe(&mut self, car: &Car) {
        self.wheel_rotation = lerp(self.wheel_rotation, PI + car.steer_pos * 50.0, 0.3);
        let speed = car.velocity.length() * 0.009;
        let mut tach = 2.0 * speed / f64::from(self.gear).sqrt();
        if self.gear < 3 && tach > 0.8 {
            self.gear += 1;
            tach = 2.0 * speed / f64::from(self.gear).sqrt();
        } else if self.gear > 1 && tach < 0.4 {
            self.gear -= 1;
        }
        self.speed = speed;
        self.tach = tach;
    }

    /// Ease the parts toward their places and the needles toward their
    /// readings (Drivey's `Dashboard.update`), once a frame.
    pub fn update(&mut self, side: DrivingSide) {
        let amount = 0.05;
        let s = side.sign();
        self.backing_x = lerp(self.backing_x, 50.0 * s, amount);
        self.wheel_x = lerp(self.wheel_x, 50.0 * s, amount);
        let gauges = [25.0 * s, 70.0 * s];
        self.speed_x = lerp(self.speed_x, gauges[0].max(gauges[1]), amount);
        self.tach_x = lerp(self.tach_x, gauges[0].min(gauges[1]), amount);
        let target = |reading: f64| lerp(GAUGE_MIN_ANGLE, GAUGE_MAX_ANGLE, reading.min(1.0));
        self.speed_needle = lerp(self.speed_needle, target(self.speed), 0.05);
        self.tach_needle = lerp(self.tach_needle, target(self.tach), 0.05);
    }

    /// Model matrices of the six parts in camera space (the camera looks
    /// down −z, y up), for a car rolled by `tilt` (×π).
    pub fn matrices(&self, tilt: f64) -> [DMat4; PARTS] {
        let object = DMat4::from_translation(DVec3::new(0.0, -0.02, 0.0))
            * DMat4::from_scale(DVec3::new(0.0018, 0.0018, 0.001))
            * DMat4::from_rotation_z(tilt * PI);
        let place = |x: f64, y: f64, z: f64, rot: f64, scale: f64| {
            object
                * DMat4::from_translation(DVec3::new(x, y, z))
                * DMat4::from_rotation_z(rot)
                * DMat4::from_scale(DVec3::new(scale, scale, 1.0))
        };
        [
            place(self.backing_x, -80.0, -110.0, 0.0, 1.0),
            place(self.speed_x, -35.0, -105.0, 0.0, 1.0 / GAUGE_SCALE),
            place(self.speed_x, -35.0, -105.0, self.speed_needle, 1.0),
            place(self.tach_x, -35.0, -105.0, 0.0, 1.0 / GAUGE_SCALE),
            place(self.tach_x, -35.0, -105.0, self.tach_needle, 1.0),
            place(
                self.wheel_x,
                -55.0,
                -100.0,
                self.wheel_rotation,
                1.0 / WHEEL_SCALE,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec4;

    #[test]
    fn parts_have_geometry_in_front_of_the_camera() {
        let model = DashboardModel::new();
        for (i, part) in model.parts.iter().enumerate() {
            assert!(part.triangle_count() > 4, "part {i}");
        }
        // The backing's outline is wider than its fill.
        let backing = &model.parts[0];
        let (mut outline, mut fill) = (0.0f32, 0.0f32);
        for v in &backing.vertices {
            if v.shade > 0.1 {
                outline = outline.max(v.pos[0].abs());
            } else {
                fill = fill.max(v.pos[0].abs());
            }
        }
        assert!(outline > fill && fill > 199.0, "{outline} {fill}");

        let dash = Dashboard::new(DrivingSide::Right);
        for m in dash.matrices(0.0) {
            let p = m * DVec4::new(0.0, 0.0, 0.0, 1.0);
            // 0.1–0.11 m in front of the camera, within a few cm of the axis.
            assert!(p.z < -0.09 && p.z > -0.12, "{p}");
            assert!(p.x.abs() < 0.2 && p.y.abs() < 0.2, "{p}");
        }
        // The wheel is on the right for right-hand traffic (x = −50 · −1).
        let wheel = dash.matrices(0.0)[5] * DVec4::new(0.0, 0.0, 0.0, 1.0);
        assert!(wheel.x < 0.0, "{wheel}");
        let left =
            Dashboard::new(DrivingSide::Left).matrices(0.0)[5] * DVec4::new(0.0, 0.0, 0.0, 1.0);
        assert!(left.x > 0.0, "{left}");
    }

    #[test]
    fn needles_follow_the_car() {
        use crate::road::RoadSpec;
        let road = RoadSpec::default().build(None, 1);
        let mut rng = fastrand::Rng::with_seed(1);
        let car = Car::place(
            &road,
            0.0,
            3.0,
            1.0,
            DrivingSide::Right,
            1.0,
            31.3,
            &mut rng,
        );
        let mut dash = Dashboard::new(DrivingSide::Right);
        for _ in 0..200 {
            dash.observe(&car);
            dash.update(DrivingSide::Right);
        }
        assert!((dash.speed - 0.2817).abs() < 0.001, "{}", dash.speed);
        assert!((dash.tach - 0.5634).abs() < 0.001, "{}", dash.tach);
        let expected = lerp(GAUGE_MIN_ANGLE, GAUGE_MAX_ANGLE, dash.speed);
        assert!((dash.speed_needle - expected).abs() < 0.01);
    }
}
