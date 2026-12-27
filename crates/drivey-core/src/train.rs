//! Steam trains on the railway level, in place of its road traffic: now
//! and then a train (an engine, its tender and a few coaches) appears far
//! ahead on the other track, comes towards the camera, passes and is gone.
//! The engine puffs steam from its chimney, and in the Cartoon look its
//! headlamp and the coach windows light up after sunset.
//!
//! The models are built in the car frame of [`crate::cargen`]: x to the
//! right, +y ahead (the front at the origin, the body behind it), z up,
//! metres.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::camera::{self, Pose};
use crate::cargen::CarModel;
use crate::level::Level;
use crate::mesh::{MeshData, Vertex};
use crate::road::Road;
use crate::weather::Streak;

/// Whether `level` runs trains instead of cars (the railway level).
pub fn runs_on(level: &Level) -> bool {
    level.name == "The Indian Pacific"
}

/// How much higher than a car's the camera rides on the railway, metres,
/// so that the eye (1 m above the ride) is level with a passing coach's
/// windows (2.25 to 3.1 m up), as if looking out of a carriage.
pub const EYE_LIFT: f64 = 1.7;

/// The [`Vertex::blink`] value of a coach window: the silhouette by day, a
/// warm light after sunset in the Cartoon look.
pub const WINDOW_BLINK: f32 = 251.0 / 255.0;

/// The [`Vertex::blink`] value of the engine's headlamp: the silhouette by day, a
/// white light after sunset in the Cartoon look.
pub const HEADLAMP_BLINK: f32 = 252.0 / 255.0;

/// One vehicle of a train.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wagon {
    /// The steam engine, at the front.
    Engine,
    /// Its tender, carrying coal and water.
    Tender,
    /// A passenger coach.
    Coach,
}

impl Wagon {
    /// Index of this wagon's model in [`build_models`].
    pub fn model(self) -> usize {
        match self {
            Wagon::Engine => 0,
            Wagon::Tender => 1,
            Wagon::Coach => 2,
        }
    }

    /// Length of the body from its front, metres.
    pub fn length(self) -> f64 {
        match self {
            Wagon::Engine => ENGINE_LENGTH,
            Wagon::Tender => TENDER_LENGTH,
            Wagon::Coach => COACH_LENGTH,
        }
    }
}

const ENGINE_LENGTH: f64 = 11.4;
const TENDER_LENGTH: f64 = 7.0;
const COACH_LENGTH: f64 = 17.0;
/// Space between one wagon's back and the next one's front, metres.
const COUPLING: f64 = 0.6;

/// Fewest and most coaches behind the tender.
const COACHES: (usize, usize) = (3, 7);

/// Where the chimney's top is on the engine, in its car frame.
const CHIMNEY_TOP: DVec3 = DVec3::new(0.0, -1.5, 4.0);

/// The train's one shade through the palette: a flat silhouette, like
/// the level's buildings.  Its windows and headlamp share it by day and
/// light up after sunset in the Cartoon look.
const SHADE: f64 = 0.07;

/// The models of an engine, a tender and a coach, in [`Wagon::model`]
/// order.
pub fn build_models() -> Vec<CarModel> {
    [engine(), tender(), coach()]
        .into_iter()
        .map(|opaque| CarModel {
            opaque,
            windows: MeshData::default(),
        })
        .collect()
}

fn vertex(p: DVec3, shade: f64, blink: f32) -> Vertex {
    Vertex {
        pos: [p.x as f32, p.y as f32, p.z as f32],
        shade: shade as f32,
        alpha: 1.0,
        fade: 0.0,
        bulge: 0.0,
        blink,
        id: 0,
    }
}

fn quad(q: [DVec3; 4], shade: f64, blink: f32, out: &mut MeshData) {
    let v = |p| vertex(p, shade, blink);
    out.vertices
        .extend([v(q[0]), v(q[1]), v(q[2]), v(q[0]), v(q[2]), v(q[3])]);
}

/// A six-sided solid from its bottom face `b` and top face `t`, each
/// four corners in the same order round.
fn solid(b: [DVec3; 4], t: [DVec3; 4], shade: f64, blink: f32, out: &mut MeshData) {
    quad(b, shade, blink, out);
    quad(t, shade, blink, out);
    for i in 0..4 {
        let j = (i + 1) % 4;
        quad([b[i], b[j], t[j], t[i]], shade, blink, out);
    }
}

/// An axis-aligned box between corners `lo` and `hi`.
fn cuboid(lo: DVec3, hi: DVec3, shade: f64, blink: f32, out: &mut MeshData) {
    let face = |z: f64| {
        [
            DVec3::new(lo.x, lo.y, z),
            DVec3::new(hi.x, lo.y, z),
            DVec3::new(hi.x, hi.y, z),
            DVec3::new(lo.x, hi.y, z),
        ]
    };
    solid(face(lo.z), face(hi.z), shade, blink, out);
}

/// A box mirrored across the centre line: from `x0` to `x1` on the right
/// and the same on the left.
fn pair(x0: f64, x1: f64, lo: DVec2, hi: DVec2, shade: f64, out: &mut MeshData) {
    for s in [1.0, -1.0] {
        let (a, b) = (s * x0, s * x1);
        cuboid(
            DVec3::new(a.min(b), lo.x, lo.y),
            DVec3::new(a.max(b), hi.x, hi.y),
            shade,
            0.0,
            out,
        );
    }
}

/// Which way a cylinder's axis runs.
#[derive(Debug, Clone, Copy)]
enum Axis {
    /// Across the vehicle (wheels).
    X,
    /// Along it (the boiler).
    Y,
    /// Upright (chimney, domes).
    Z,
}

/// A closed cylinder of `radius` round `center`, `length` long along
/// `axis`.
fn cylinder(
    center: DVec3,
    axis: Axis,
    radius: f64,
    length: f64,
    shade: f64,
    blink: f32,
    out: &mut MeshData,
) {
    const SEGMENTS: usize = 24;
    let at = |i: usize, h: f64| {
        let a = i as f64 / SEGMENTS as f64 * TAU;
        let (c, s) = (radius * a.cos(), radius * a.sin());
        center
            + match axis {
                Axis::X => DVec3::new(h, c, s),
                Axis::Y => DVec3::new(c, h, s),
                Axis::Z => DVec3::new(c, s, h),
            }
    };
    let (top, bottom) = (length / 2.0, -length / 2.0);
    let along = |h: f64| {
        center
            + match axis {
                Axis::X => DVec3::new(h, 0.0, 0.0),
                Axis::Y => DVec3::new(0.0, h, 0.0),
                Axis::Z => DVec3::new(0.0, 0.0, h),
            }
    };
    let (c_top, c_bottom) = (along(top), along(bottom));
    let v = |p| vertex(p, shade, blink);
    for i in 0..SEGMENTS {
        let (a0, a1) = (at(i, top), at(i + 1, top));
        let (b0, b1) = (at(i, bottom), at(i + 1, bottom));
        quad([a0, b0, b1, a1], shade, blink, out);
        out.vertices
            .extend([v(c_top), v(a0), v(a1), v(c_bottom), v(b1), v(b0)]);
    }
}

/// A pair of wheels on one axle, `radius` big, centred `y` along the
/// vehicle, just outside the rails.
fn axle(y: f64, radius: f64, out: &mut MeshData) {
    for s in [1.0, -1.0] {
        cylinder(
            DVec3::new(s * 0.78, y, radius),
            Axis::X,
            radius,
            0.14,
            SHADE,
            0.0,
            out,
        );
        cylinder(
            DVec3::new(s * 0.86, y, radius),
            Axis::X,
            radius * 0.35,
            0.08,
            SHADE,
            0.0,
            out,
        );
    }
}

/// Buffers at one end, `y` along the vehicle, pointing `dir` (+1 ahead).
fn buffers(y: f64, dir: f64, out: &mut MeshData) {
    for s in [1.0, -1.0] {
        cylinder(
            DVec3::new(s * 0.85, y + dir * 0.2, 1.05),
            Axis::Y,
            0.16,
            0.4,
            SHADE,
            0.0,
            out,
        );
    }
}

fn engine() -> MeshData {
    let mut m = MeshData::default();
    let boiler_z = 2.25;
    // Running board and frame.
    cuboid(
        DVec3::new(-1.3, -ENGINE_LENGTH, 1.15),
        DVec3::new(1.3, -0.3, 1.3),
        SHADE,
        0.0,
        &mut m,
    );
    cuboid(
        DVec3::new(-0.6, -ENGINE_LENGTH + 0.2, 0.55),
        DVec3::new(0.6, -0.4, 1.15),
        SHADE,
        0.0,
        &mut m,
    );
    // Smokebox and boiler, with bands.
    cylinder(
        DVec3::new(0.0, -1.3, boiler_z),
        Axis::Y,
        0.92,
        1.4,
        SHADE,
        0.0,
        &mut m,
    );
    cylinder(
        DVec3::new(0.0, -4.85, boiler_z),
        Axis::Y,
        0.85,
        5.7,
        SHADE,
        0.0,
        &mut m,
    );
    for y in [-2.3, -4.8, -7.3] {
        cylinder(
            DVec3::new(0.0, y, boiler_z),
            Axis::Y,
            0.88,
            0.12,
            SHADE,
            0.0,
            &mut m,
        );
    }
    // Chimney with its lip, steam dome and sand dome.
    cylinder(
        DVec3::new(0.0, CHIMNEY_TOP.y, 3.35),
        Axis::Z,
        0.26,
        1.3,
        SHADE,
        0.0,
        &mut m,
    );
    cylinder(
        DVec3::new(0.0, CHIMNEY_TOP.y, CHIMNEY_TOP.z - 0.1),
        Axis::Z,
        0.36,
        0.2,
        SHADE,
        0.0,
        &mut m,
    );
    cylinder(
        DVec3::new(0.0, -4.4, 3.15),
        Axis::Z,
        0.4,
        0.6,
        SHADE,
        0.0,
        &mut m,
    );
    cylinder(
        DVec3::new(0.0, -6.2, 3.1),
        Axis::Z,
        0.32,
        0.5,
        SHADE,
        0.0,
        &mut m,
    );
    // Headlamp on the smokebox front.
    cylinder(
        DVec3::new(0.0, -0.5, 3.0),
        Axis::Y,
        0.22,
        0.2,
        SHADE,
        HEADLAMP_BLINK,
        &mut m,
    );
    // Cab with side windows, and its roof.
    let cab = (-ENGINE_LENGTH + 0.3, -7.8);
    cuboid(
        DVec3::new(-1.3, cab.0, 1.3),
        DVec3::new(1.3, cab.1, 3.7),
        SHADE,
        0.0,
        &mut m,
    );
    pair(
        1.3,
        1.32,
        DVec2::new(cab.1 - 1.6, 2.6),
        DVec2::new(cab.1 - 0.4, 3.4),
        SHADE,
        &mut m,
    );
    cuboid(
        DVec3::new(-1.45, cab.0 - 0.3, 3.7),
        DVec3::new(1.45, cab.1 + 0.3, 3.9),
        SHADE,
        0.0,
        &mut m,
    );
    // Cylinders either side at the front.
    pair(
        1.0,
        1.4,
        DVec2::new(-2.7, 0.8),
        DVec2::new(-1.3, 1.5),
        SHADE,
        &mut m,
    );
    // Cowcatcher: a wedge under the front.
    solid(
        [
            DVec3::new(-1.1, 0.4, 0.12),
            DVec3::new(1.1, 0.4, 0.12),
            DVec3::new(1.1, -0.5, 0.12),
            DVec3::new(-1.1, -0.5, 0.12),
        ],
        [
            DVec3::new(-1.1, -0.2, 1.1),
            DVec3::new(1.1, -0.2, 1.1),
            DVec3::new(1.1, -0.5, 1.1),
            DVec3::new(-1.1, -0.5, 1.1),
        ],
        SHADE,
        0.0,
        &mut m,
    );
    buffers(-0.3, 1.0, &mut m);
    // Leading wheels, three big driving wheels a side joined by a rod,
    // and a trailing pair under the cab.
    axle(-1.9, 0.42, &mut m);
    for y in [-3.4, -5.1, -6.8] {
        axle(y, 0.78, &mut m);
    }
    pair(
        0.92,
        0.98,
        DVec2::new(-6.9, 0.62),
        DVec2::new(-3.3, 0.78),
        SHADE,
        &mut m,
    );
    axle(-9.6, 0.5, &mut m);
    m
}

fn tender() -> MeshData {
    let mut m = MeshData::default();
    let l = TENDER_LENGTH;
    cuboid(
        DVec3::new(-1.25, -l, 0.95),
        DVec3::new(1.25, -0.2, 1.1),
        SHADE,
        0.0,
        &mut m,
    );
    cuboid(
        DVec3::new(-1.3, -l + 0.2, 1.1),
        DVec3::new(1.3, -0.4, 3.0),
        SHADE,
        0.0,
        &mut m,
    );
    // Coal heaped in the front half.
    solid(
        [
            DVec3::new(-1.15, -0.6, 3.0),
            DVec3::new(1.15, -0.6, 3.0),
            DVec3::new(1.15, -4.0, 3.0),
            DVec3::new(-1.15, -4.0, 3.0),
        ],
        [
            DVec3::new(-0.7, -1.1, 3.5),
            DVec3::new(0.7, -1.1, 3.5),
            DVec3::new(0.7, -3.4, 3.5),
            DVec3::new(-0.7, -3.4, 3.5),
        ],
        SHADE,
        0.0,
        &mut m,
    );
    for y in [-1.3, -3.5, -5.7] {
        axle(y, 0.45, &mut m);
    }
    // A skirt down each side, just outside the wheels, joining them to
    // the frame and hiding their upper halves.
    for s in [1.0_f64, -1.0] {
        cuboid(
            DVec3::new((s * 0.87).min(s * 0.95), -l + 0.3, 0.5),
            DVec3::new((s * 0.87).max(s * 0.95), -0.5, 1.0),
            SHADE,
            0.0,
            &mut m,
        );
    }
    buffers(-l, -1.0, &mut m);
    m
}

fn coach() -> MeshData {
    let mut m = MeshData::default();
    let l = COACH_LENGTH;
    let (front, back) = (-0.4, -l + 0.4);
    // Underframe and body.
    cuboid(
        DVec3::new(-1.2, back, 0.9),
        DVec3::new(1.2, front, 1.1),
        SHADE,
        0.0,
        &mut m,
    );
    cuboid(
        DVec3::new(-1.35, back, 1.1),
        DVec3::new(1.35, front, 3.5),
        SHADE,
        0.0,
        &mut m,
    );
    // A rounded roof: two slopes and a flat top.
    solid(
        [
            DVec3::new(-1.38, back, 3.5),
            DVec3::new(1.38, back, 3.5),
            DVec3::new(1.38, front, 3.5),
            DVec3::new(-1.38, front, 3.5),
        ],
        [
            DVec3::new(-0.8, back, 3.95),
            DVec3::new(0.8, back, 3.95),
            DVec3::new(0.8, front, 3.95),
            DVec3::new(-0.8, front, 3.95),
        ],
        SHADE,
        0.0,
        &mut m,
    );
    // Windows down both sides, and a door near each end.
    let windows = 9;
    let (first, last) = (front - 2.0, back + 2.0);
    let step = (first - last) / f64::from(windows);
    for i in 0..windows {
        let y0 = first - step * f64::from(i) - 0.25;
        let y1 = y0 - step + 0.5;
        for s in [1.0_f64, -1.0] {
            cuboid(
                DVec3::new((s * 1.35).min(s * 1.37), y1, 2.25),
                DVec3::new((s * 1.35).max(s * 1.37), y0, 3.1),
                SHADE,
                WINDOW_BLINK,
                &mut m,
            );
        }
    }
    for y in [front - 0.7, back + 1.5] {
        pair(
            1.35,
            1.37,
            DVec2::new(y - 0.8, 1.2),
            DVec2::new(y, 3.2),
            SHADE,
            &mut m,
        );
    }
    // Gangways to the neighbours.
    for (y0, y1) in [(front, 0.0), (-l, back)] {
        cuboid(
            DVec3::new(-0.6, y0, 1.2),
            DVec3::new(0.6, y1, 3.2),
            SHADE,
            0.0,
            &mut m,
        );
    }
    // Two bogies of two axles.
    for c in [-3.0, -l + 3.0] {
        cuboid(
            DVec3::new(-0.95, c - 1.5, 0.4),
            DVec3::new(0.95, c + 1.5, 0.9),
            SHADE,
            0.0,
            &mut m,
        );
        axle(c + 1.0, 0.45, &mut m);
        axle(c - 1.0, 0.45, &mut m);
    }
    m
}

/// A train on the other track.
#[derive(Debug, Clone)]
struct Train {
    /// Where the engine's front is, metres along the road (it runs
    /// towards smaller values: against the road's direction).
    front: f64,
    /// Metres a second.
    speed: f64,
    wagons: Vec<Wagon>,
}

impl Train {
    fn length(&self) -> f64 {
        self.wagons.iter().map(|w| w.length() + COUPLING).sum()
    }
}

/// A puff of steam, fixed in the air where it left the chimney.
#[derive(Debug, Clone)]
struct Puff {
    from: DVec3,
    age: f64,
    life: f64,
    /// Sideways drift, metres a second.
    drift: DVec2,
}

impl Puff {
    fn center(&self) -> DVec3 {
        let rise = 2.6 * (1.0 - (-self.age * 0.9).exp()) + 0.3 * self.age;
        self.from + (self.drift * self.age).extend(rise)
    }

    fn radius(&self) -> f64 {
        0.4 + 1.9 * (1.0 - (-self.age * 1.2).exp())
    }

    fn alpha(&self) -> f64 {
        let k = self.age / self.life;
        ((1.0 - k) / 0.4).clamp(0.0, 1.0)
    }
}

/// Seconds between one train leaving and the next being placed (later
/// while no hidden spot is in reach).
const GAP: (f64, f64) = (5.0, 45.0);
/// The first train of a visit appears within this many seconds.
const FIRST: f64 = 40.0;
/// A train appears this many seconds' closing distance ahead …
const APPROACH_SECONDS: f64 = 45.0;
/// … or as near to it as a hidden spot allows (see [`HIDDEN_DEGREES`]),
/// no nearer or farther than these (metres), and within this fraction of
/// the loop.
const APPROACH: (f64, f64) = (300.0, 2500.0);
const APPROACH_LOOP: f64 = 0.45;
/// A new train is placed only where every part of it lies more than
/// this far off the camera's heading, so it comes into view round a bend
/// instead of appearing in sight; wide enough for a panorama of screens
/// ([`camera::PANORAMA_MAX_DEGREES`]) with a margin.
const HIDDEN_DEGREES: f64 = 110.0;
/// Spacing, metres, of the spots tried and of the points checked along a
/// train.
const HIDDEN_STEP: f64 = 10.0;
/// Where a train must not pass the camera: from this far before a town
/// (where it is in view ahead) to this far after it, metres beyond the
/// town's own reach.
const QUIET: (f64, f64) = (600.0, 150.0);
/// Seconds before trying again when no hidden spot is in reach.
const RETRY: f64 = 0.5;
/// A train is gone when its last coach is this far behind, metres.
const GONE_BEHIND: f64 = 150.0;
/// A train's speed as a fraction of the camera's.
const SPEED: (f64, f64) = (0.85, 1.1);
/// Seconds between puffs, and how long one lasts.
const PUFF_EVERY: f64 = 0.11;
const PUFF_LIFE: (f64, f64) = (3.0, 4.0);
/// The steam's shade through the palette.
const STEAM_SHADE: f32 = 0.7;

/// The trains of a drive on the railway level.
#[derive(Debug, Clone)]
pub struct Trains {
    rng: fastrand::Rng,
    /// Seconds until the next train appears.
    wait: f64,
    /// Metres ahead the next train appears instead of the usual
    /// distance (the first one, when checking by eye).
    first_at: Option<f64>,
    train: Option<Train>,
    /// How far the other track lies from the road's centre line, metres
    /// along the road's left normal.
    lane: f64,
    puffs: Vec<Puff>,
    puff_clock: f64,
    smoke: Vec<Streak>,
    /// Stretches of the road, (from, to) in metres, where trains must
    /// not pass the camera.
    quiet: Vec<(f64, f64)>,
}

impl Trains {
    /// Trains on the track `lane` metres along the road's left normal.
    /// With `first_at`, the first train appears at once, that many metres
    /// ahead (for checking by eye); otherwise within the first
    /// [`FIRST`] seconds.
    pub fn new(seed: u64, lane: f64, first_at: Option<f64>) -> Trains {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0x7EA1);
        let wait = if first_at.is_some() {
            0.0
        } else {
            rng.f64() * FIRST
        };
        Trains {
            rng,
            wait,
            first_at,
            train: None,
            lane,
            puffs: Vec::new(),
            puff_clock: 0.0,
            smoke: Vec::new(),
            quiet: Vec::new(),
        }
    }

    /// Keep the trains from passing the camera while one of the towns
    /// at `places` (metres along the road, each reaching `reach` back
    /// and on) is in view, so that a train does not hide it.
    pub fn keeping_clear_of(mut self, places: &[f64], reach: (f64, f64)) -> Trains {
        self.quiet = places
            .iter()
            .map(|&s| (s - reach.0 - QUIET.0, s + reach.1 + QUIET.1))
            .collect();
        self
    }

    /// Advance `dt` seconds with the camera `me` metres along `road`,
    /// going `my_speed` metres a second the road's way.
    pub fn step(&mut self, dt: f64, road: &Road, level: &Level, me: f64, my_speed: f64) {
        let length = road.length();
        if length <= 0.0 {
            return;
        }
        if let Some(train) = &mut self.train {
            train.front = (train.front - train.speed * dt).rem_euclid(length);
            if ahead(train.front, me, length) + train.length() < -GONE_BEHIND {
                self.train = None;
                self.wait = lerp_range(GAP, self.rng.f64());
            }
        } else {
            self.wait -= dt;
            if self.wait <= 0.0 {
                let speed = my_speed.max(1.0) * lerp_range(SPEED, self.rng.f64());
                let coaches = self.rng.usize(COACHES.0..=COACHES.1);
                let train = Train {
                    front: 0.0,
                    speed,
                    wagons: [Wagon::Engine, Wagon::Tender]
                        .into_iter()
                        .chain(std::iter::repeat_n(Wagon::Coach, coaches))
                        .collect(),
                };
                let distance = match self.first_at.take() {
                    Some(distance) => Some(distance),
                    None => {
                        let wanted = (my_speed + speed) * APPROACH_SECONDS;
                        let clear = |d: f64| {
                            let meets = passing(me, my_speed, speed, d, train.length());
                            self.quiet
                                .iter()
                                .all(|&zone| !overlaps(meets, zone, length))
                        };
                        hidden_spot(road, me, train.length(), wanted, clear)
                    }
                };
                match distance {
                    Some(distance) => {
                        self.train = Some(Train {
                            front: (me + distance).rem_euclid(length),
                            ..train
                        });
                        tracing::debug!(distance, speed, coaches, "train coming");
                    }
                    None => self.wait = RETRY,
                }
            }
        }
        self.step_steam(dt, road, level);
    }

    fn step_steam(&mut self, dt: f64, road: &Road, level: &Level) {
        for puff in &mut self.puffs {
            puff.age += dt;
        }
        self.puffs.retain(|p| p.age < p.life);
        let chimney = self.train.as_ref().map(|train| {
            let pose = self.pose(road, level, train.front, Wagon::Engine.length());
            camera::car_model(&pose).transform_point3(CHIMNEY_TOP)
        });
        if let Some(chimney) = chimney {
            self.puff_clock += dt;
            while self.puff_clock >= PUFF_EVERY {
                self.puff_clock -= PUFF_EVERY;
                let angle = self.rng.f64() * TAU;
                self.puffs.push(Puff {
                    from: chimney,
                    age: self.puff_clock,
                    life: lerp_range(PUFF_LIFE, self.rng.f64()),
                    drift: DVec2::from_angle(angle) * (0.3 + 0.4 * self.rng.f64()),
                });
            }
        } else {
            self.puff_clock = 0.0;
        }
        self.smoke = self
            .puffs
            .iter()
            .map(|p| {
                let c = p.center();
                let a = c.as_vec3().to_array();
                let b = (c + DVec3::Z * 0.01).as_vec3().to_array();
                Streak::line(
                    a,
                    b,
                    (2.0 * p.radius()) as f32,
                    STEAM_SHADE,
                    p.alpha() as f32,
                    1.0,
                )
            })
            .collect();
    }

    /// The pose of a wagon `length` long whose front is `front` metres
    /// along the road, facing against the road: its front and back both
    /// on the track, so it follows the curves.
    fn pose(&self, road: &Road, level: &Level, front: f64, length: f64) -> Pose {
        let total = road.length();
        let on_track = |s: f64| {
            let t = (s / total).rem_euclid(1.0);
            (
                road.point(t) + road.normal(t) * self.lane,
                level.elevation(t),
            )
        };
        let (head, head_z) = on_track(front);
        let (tail, tail_z) = on_track(front + length);
        let dir = head - tail;
        Pose {
            angle: dir.y.atan2(dir.x),
            height: head_z,
            climb: ((head_z - tail_z) / length.max(1e-6)).atan(),
            ..Pose::new(head, 0.0)
        }
    }

    /// Each wagon of the train now, with its pose (none between trains).
    pub fn wagons(&self, road: &Road, level: &Level) -> Vec<(Wagon, Pose)> {
        let Some(train) = &self.train else {
            return Vec::new();
        };
        let mut front = train.front;
        train
            .wagons
            .iter()
            .map(|&w| {
                let pose = self.pose(road, level, front, w.length());
                front += w.length() + COUPLING;
                (w, pose)
            })
            .collect()
    }

    /// The steam now, as round puffs for the renderer.
    pub fn smoke(&self) -> &[Streak] {
        &self.smoke
    }
}

/// Where the camera will be, (from, to) in metres along the road, while a
/// train `train_length` long whose front is `distance` ahead passes it,
/// the camera at `me` going `my_speed` and the train `speed` the other
/// way.
fn passing(me: f64, my_speed: f64, speed: f64, distance: f64, train_length: f64) -> (f64, f64) {
    let closing = (my_speed + speed).max(1e-6);
    let at = |d: f64| me + my_speed * d / closing;
    (at(distance), at(distance + train_length))
}

/// Whether the stretches `a` and `b` (from, to, metres along) meet on a
/// loop `length` round.
fn overlaps(a: (f64, f64), b: (f64, f64), length: f64) -> bool {
    (-1..=1).any(|k| {
        let shift = f64::from(k) * length;
        let start = a.0 - (a.0 / length).floor() * length;
        let a = (start, start + (a.1 - a.0));
        let b0 = b.0 - (b.0 / length).floor() * length + shift;
        let b = (b0, b0 + (b.1 - b.0));
        a.0 < b.1 && b.0 < a.1
    })
}

/// Metres ahead of `me` on `road` to place the front of a train
/// `train_length` long so that none of it is in view, the nearest such
/// spot to `wanted` within [`APPROACH`] and [`APPROACH_LOOP`] of the
/// loop; `None` when the track in reach is all in view.
fn hidden_spot(
    road: &Road,
    me: f64,
    train_length: f64,
    wanted: f64,
    clear: impl Fn(f64) -> bool,
) -> Option<f64> {
    let length = road.length();
    let eye = road.point(me / length);
    let heading = road.tangent(me / length);
    let limit = HIDDEN_DEGREES.to_radians();
    let hidden = |distance: f64| {
        let points = (train_length / HIDDEN_STEP).ceil() as usize;
        (0..=points).all(|i| {
            let s = (me + distance + i as f64 * HIDDEN_STEP).rem_euclid(length);
            let to = road.point(s / length) - eye;
            to.angle_to(heading).abs() > limit
        })
    };
    let far = APPROACH.1.min(length * APPROACH_LOOP);
    let spots = ((far - APPROACH.0) / HIDDEN_STEP).floor().max(0.0) as usize;
    (0..=spots)
        .map(|i| APPROACH.0 + i as f64 * HIDDEN_STEP)
        .filter(|&d| clear(d) && hidden(d))
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
}

/// How far `s` lies ahead of `me` on a loop `length` metres round, from
/// half a loop behind to half a loop ahead.
fn ahead(s: f64, me: f64, length: f64) -> f64 {
    let d = (s - me).rem_euclid(length);
    if d > length / 2.0 { d - length } else { d }
}

fn lerp_range((lo, hi): (f64, f64), k: f64) -> f64 {
    lo + (hi - lo) * k
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level() -> Level {
        Level::builtin("TrainTracks").unwrap().unwrap()
    }

    fn bounds(mesh: &MeshData) -> (DVec3, DVec3) {
        mesh.vertices
            .iter()
            .fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), v| {
                let p = DVec3::new(v.pos[0].into(), v.pos[1].into(), v.pos[2].into());
                (lo.min(p), hi.max(p))
            })
    }

    #[test]
    fn only_the_railway_runs_trains() {
        assert!(runs_on(&level()));
        assert!(!runs_on(&Level::builtin("City").unwrap().unwrap()));
    }

    #[test]
    fn models_fit_their_lengths_and_the_gauge() {
        let models = build_models();
        for w in [Wagon::Engine, Wagon::Tender, Wagon::Coach] {
            let (lo, hi) = bounds(&models[w.model()].opaque);
            // Buffers reach into the coupling gap.
            assert!(
                hi.y <= 0.45 && lo.y >= -w.length() - COUPLING,
                "{w:?}: {lo} {hi}"
            );
            assert!((lo.x + hi.x).abs() < 1e-3, "{w:?} not symmetric");
            assert!(hi.x < 1.5 && lo.z >= 0.0 && hi.z < 4.1, "{w:?}: {lo} {hi}");
        }
        let engine = &models[0].opaque;
        assert!(engine.vertices.iter().any(|v| v.blink == HEADLAMP_BLINK));
        assert!(
            models[2]
                .opaque
                .vertices
                .iter()
                .any(|v| v.blink == WINDOW_BLINK)
        );
    }

    #[test]
    fn a_train_comes_passes_and_goes_and_others_follow() {
        let level = level();
        let models = level.model(3).unwrap();
        let road = models.main_road();
        let length = road.length();
        let mut trains = Trains::new(3, 2.5, None);
        let (dt, speed) = (1.0 / 30.0, 18.0);
        let mut me = 0.0;
        let (mut passes, mut was_on) = (0, false);
        let mut nearest = f64::INFINITY;
        // 20 minutes of driving.
        for _ in 0..(20 * 60 * 30) {
            me = (me + speed * dt) % length;
            trains.step(dt, road, &level, me, speed);
            let on = trains.train.is_some();
            if on && !was_on {
                // It appears out of sight.
                let eye = road.point(me / length);
                let heading = road.tangent(me / length);
                for (_, pose) in trains.wagons(road, &level) {
                    let off = (pose.position - eye).angle_to(heading).abs();
                    assert!(off.to_degrees() > HIDDEN_DEGREES - 2.0, "{off}");
                }
            }
            if on {
                let wagons = trains.wagons(road, &level);
                assert_eq!(wagons[0].0, Wagon::Engine);
                assert!(wagons.len() >= 5 && wagons.len() <= 9);
                let me_at = road.point(me / length);
                nearest = nearest.min(wagons[0].1.position.distance(me_at));
            }
            if was_on && !on {
                passes += 1;
            }
            was_on = on;
        }
        // About one every 1.5 minutes.
        assert!((9..=17).contains(&passes), "{passes} trains in 20 minutes");
        // It passed right beside us, on the other track.
        assert!(nearest < 4.0, "nearest {nearest}");
        assert!(!trains.smoke().is_empty() || trains.train.is_none());
    }

    #[test]
    fn trains_keep_clear_of_the_towns() {
        let level = level();
        let models = level.model(3).unwrap();
        let road = models.main_road();
        let length = road.length();
        let towns = [1000.0, 3500.0];
        let reach = (35.0, 60.0);
        let mut trains = Trains::new(3, 2.5, None).keeping_clear_of(&towns, reach);
        let (dt, speed) = (1.0 / 30.0, 18.8);
        let mut me: f64 = 0.0;
        let mut passes = 0;
        let mut last_ahead = f64::INFINITY;
        for _ in 0..(40 * 60 * 30) {
            me = (me + speed * dt) % length;
            trains.step(dt, road, &level, me, speed);
            let Some(train) = &trains.train else {
                last_ahead = f64::INFINITY;
                continue;
            };
            let now = ahead(train.front, me, length);
            if last_ahead > 0.0 && now <= 0.0 && last_ahead.is_finite() {
                passes += 1;
                for &town in &towns {
                    let zone = (town - reach.0 - QUIET.0, town + reach.1 + QUIET.1);
                    assert!(
                        !overlaps((me, me + 1.0), zone, length),
                        "met at {me} near the town at {town}"
                    );
                }
            }
            last_ahead = now;
        }
        assert!(passes > 5, "{passes} trains in 40 minutes");
    }

    #[test]
    fn stretches_overlap_round_the_loop() {
        assert!(overlaps((90.0, 110.0), (100.0, 200.0), 1000.0));
        assert!(!overlaps((210.0, 220.0), (100.0, 200.0), 1000.0));
        // Across the loop's start.
        assert!(overlaps((990.0, 1010.0), (-50.0, 5.0), 1000.0));
        assert!(overlaps((5.0, 10.0), (950.0, 1020.0), 1000.0));
        assert!(!overlaps((500.0, 510.0), (950.0, 1020.0), 1000.0));
    }

    #[test]
    fn wagons_follow_each_other_along_the_track() {
        let level = level();
        let models = level.model(5).unwrap();
        let road = models.main_road();
        let mut trains = Trains::new(5, 2.5, Some(300.0));
        trains.step(0.01, road, &level, 0.0, 18.0);
        let wagons = trains.wagons(road, &level);
        for pair in wagons.windows(2) {
            let ((a, pa), (_, pb)) = (pair[0], pair[1]);
            let gap = pa.position.distance(pb.position);
            assert!((gap - a.length() - COUPLING).abs() < 0.5, "gap {gap}");
        }
        // Coming towards us: facing against the road.
        let t = (wagons[0].1.position - road.point(300.0 / road.length())).length();
        assert!(t < 3.0);
        let facing = DVec2::from_angle(wagons[0].1.angle);
        assert!(facing.dot(road.tangent(300.0 / road.length())) < -0.9);
    }

    #[test]
    fn steam_rises_grows_and_fades() {
        let p = Puff {
            from: DVec3::ZERO,
            age: 0.0,
            life: 3.0,
            drift: DVec2::ZERO,
        };
        let later = Puff {
            age: 2.9,
            ..p.clone()
        };
        assert!(later.center().z > p.center().z + 2.0);
        assert!(later.radius() > p.radius() * 3.0);
        assert_eq!(p.alpha(), 1.0);
        assert!(later.alpha() < 0.1);
    }
}
