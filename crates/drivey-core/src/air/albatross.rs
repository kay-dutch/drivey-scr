//! The Albatross of Jules Verne's *Robur the Conqueror* (1886): a long
//! airship hull with pointed ends, deckhouses, rows of masts each crowned
//! by a pair of turning lift screws, a propeller at the bow and at the
//! stern.  It crosses the sky now and then, fast, and is gone again.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use crate::coast::BEAM_BLINK;
use crate::mesh::{MeshData, Vertex};
use crate::road::Road;
use crate::shapes::{Mesh, range};
use crate::train::WINDOW_BLINK;

use super::{AZURE, OCHRE, RED, stripe_blink};

/// How many drawings of the screws turning the model comes in: the pose
/// steps through them, so the screws spin.
pub(super) const FRAMES: usize = 4;
/// How fast it steps through them, frames a second.
const FRAME_RATE: f64 = 30.0;

/// One dark tone, like the railway's trains and towns.
const SHADE: f64 = 0.07;
/// Its length, metres (Verne gives thirty).
const LENGTH: f64 = 36.0;
/// It flies round the railway the other way from the viewer, forever:
/// its speed (metres a second), how far to the side of the track it
/// keeps and how high, both swaying slowly between these over `SWAY`
/// metres of its way, and over how far its way is smoothed (metres either
/// side), so it rounds the bends wide instead of tracing each kink.
const SPEED: (f64, f64) = (13.0, 17.0);
const OFFSET: (f64, f64) = (110.0, 200.0);
const HEIGHT: (f64, f64) = (45.0, 80.0);
const SWAY: f64 = 1800.0;
const SMOOTH: f64 = 200.0;
/// Spacing of the points of its way, metres.
const WAY_STEP: f64 = 5.0;
/// Twice a lap it crosses over the railway to its other side, in an S
/// over this many metres of its way; the first crossing comes within the
/// first `FIRST_CROSS` of the loop and the second `CROSS_APART` of the
/// loop after it.
const CROSS_SPAN: f64 = 350.0;
const FIRST_CROSS: (f64, f64) = (0.1, 0.4);
const CROSS_APART: (f64, f64) = (0.3, 0.5);
/// It banks into its turns, more than a real one would so that it
/// shows: the turn's curvature (over `TURN_SPAN` metres of its way) times
/// its speed squared over gravity, times `BANK_GAIN`, up to `BANK_MAX`
/// radians.
const TURN_SPAN: f64 = 40.0;
const BANK_GAIN: f64 = 6.0;
const BANK_MAX: f64 = 0.45;
const GRAVITY: f64 = 9.81;
/// Portholes along each side of the hull.
const PORTHOLES: u32 = 12;
/// The [`Vertex::blink`] value of a porthole: brass by day, lit warm
/// after sunset (the shader's code 239), in the Cartoon look.
const PORTHOLE_BLINK: f32 = 239.0 / 255.0;
/// The searchlight in the bow: how far down from level it points
/// (radians), how far it reaches (metres; its far end stays well above
/// the ground at the lowest flying height), its half-width at the lamp
/// and at its far end, and its opacity along it: at the lamp, at the
/// fraction `SEARCH_KNEE` of its length, and none at the far end, so most
/// of the fading comes early.
const SEARCH_DIP: f64 = 0.35;
const SEARCH_LENGTH: f64 = 80.0;
const SEARCH_NEAR: f64 = 0.4;
const SEARCH_FAR: f64 = 8.0;
const SEARCH_ALPHA: (f32, f32) = (0.3, 0.07);
const SEARCH_KNEE: f64 = 0.35;
/// Stars round the sun on the flag.
const FLAG_STARS: u32 = 18;

/// The model drawn with the screws at frame `frame`, and its lanterns
/// (bow and stern, lit after sunset).
pub(super) fn model(frame: usize) -> (MeshData, Vec<DVec3>) {
    let mut m = Mesh::new(SHADE);
    let half = LENGTH / 2.0;
    let beam = LENGTH * 0.06;
    let depth = LENGTH * 0.07;
    // The hull: sections from stern to bow, pointed at both ends, the deck
    // at z = 0.
    let section = |s: f64| -> Vec<DVec3> {
        let k = (s * PI).sin().powf(0.55);
        let w = beam * k;
        let d = depth * (0.25 + 0.75 * k);
        let y = (s - 0.5) * LENGTH;
        [
            (-1.0, 0.0),
            (-0.99, -0.24),
            (-0.97, -0.4),
            (-0.65, -0.85),
            (0.0, -1.0),
            (0.65, -0.85),
            (0.97, -0.4),
            (0.99, -0.24),
            (1.0, 0.0),
        ]
        .iter()
        .map(|&(x, z)| DVec3::new(x * w.max(0.05), y, z * d))
        .collect()
    };
    let rings: Vec<Vec<DVec3>> = (0..=24).map(|i| section(f64::from(i) / 24.0)).collect();
    m.cap(&rings[0]);
    m.cap(&rings[24]);
    // Painted in the Cartoon look: a red band along the top of each side,
    // azure below; the deck (the last segment, side to side) stays dark.
    let n = rings[0].len();
    for pair in rings.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        for i in 0..n - 1 {
            let paint = if i == 0 || i == n - 2 { RED } else { AZURE };
            m.quad_blink([a[i], a[i + 1], b[i + 1], b[i]], stripe_blink(paint));
        }
        m.quad([a[n - 1], a[0], b[0], b[n - 1]]);
    }
    // Deckhouses, their windows lit after sunset.
    for (at, long) in [(-0.22, 0.14), (0.02, 0.16), (0.26, 0.12)] {
        let (y0, y1) = ((at - long / 2.0) * LENGTH, (at + long / 2.0) * LENGTH);
        let (w, h) = (beam * 0.55, 1.8);
        let corners = |z: f64| {
            vec![
                DVec3::new(-w, y0, z),
                DVec3::new(w, y0, z),
                DVec3::new(w, y1, z),
                DVec3::new(-w, y1, z),
            ]
        };
        m.rings(&[corners(0.0), corners(h)]);
        let windows = 4;
        for side in [-1.0, 1.0] {
            for k in 0..windows {
                let a = y0 + (y1 - y0) * (f64::from(k) + 0.3) / f64::from(windows);
                let b = y0 + (y1 - y0) * (f64::from(k) + 0.7) / f64::from(windows);
                let x = side * w * 1.02;
                m.quad_blink(
                    [
                        DVec3::new(x, a, h * 0.4),
                        DVec3::new(x, b, h * 0.4),
                        DVec3::new(x, b, h * 0.75),
                        DVec3::new(x, a, h * 0.75),
                    ],
                    WINDOW_BLINK,
                );
            }
        }
    }
    // The masts: a row along each side and a taller one down the middle,
    // each crowned by two screws turning opposite ways.
    let turn = frame as f64 / FRAMES as f64 * PI / 2.0;
    let mut masts: Vec<(f64, f64, f64)> = Vec::new();
    for i in 0..15 {
        let s = -0.38 + 0.76 * f64::from(i) / 14.0;
        let h = 7.0 + 2.0 * (1.0 - (s / 0.4).powi(2));
        masts.push((-beam * 0.8, s * LENGTH, h));
        masts.push((beam * 0.8, s * LENGTH, h));
    }
    for i in 0..7 {
        let s = -0.3 + 0.6 * f64::from(i) / 6.0;
        masts.push((0.0, s * LENGTH, 10.5 + 1.5 * (1.0 - (s / 0.3).powi(2))));
    }
    for (k, &(x, y, h)) in masts.iter().enumerate() {
        let foot = DVec3::new(x, y, 0.0);
        let top = DVec3::new(x, y, h);
        m.wire(foot, top, 0.14, 0.0);
        let offset = k as f64 * 0.7;
        for (z, dir) in [(h, 1.0), (h - 0.7, -1.0)] {
            screw(&mut m, DVec3::new(x, y, z), 1.5, 2, offset + dir * turn);
        }
    }
    // Stays from the bow and stern to the middle masts' tops.
    let tallest = masts[30..].iter().map(|m| m.2).fold(0.0, f64::max);
    for (from, to) in [(-half * 0.95, -0.3), (half * 0.95, 0.3)] {
        m.wire(
            DVec3::new(0.0, from, 0.0),
            DVec3::new(0.0, to * LENGTH, tallest - 1.0),
            0.06,
            0.0,
        );
    }
    // Round brass portholes along each side, below the red band.
    for i in 0..PORTHOLES {
        let s = 0.2 + 0.6 * f64::from(i) / f64::from(PORTHOLES - 1);
        let k = (s * PI).sin().powf(0.55);
        let z = -0.42 * depth * (0.25 + 0.75 * k);
        for side in [-1.0, 1.0] {
            let centre = DVec3::new(side * (0.97 * beam * k + 0.04), (s - 0.5) * LENGTH, z);
            disc(&mut m, centre, DVec3::Y, DVec3::Z, 0.38, 10, PORTHOLE_BLINK);
        }
    }
    // A red pennant streaming back from the tallest middle mast.
    let pennant = DVec3::new(0.0, 0.0, tallest + 0.3);
    m.quad_blink(
        [
            pennant,
            pennant + DVec3::new(0.0, 0.0, 1.0),
            pennant + DVec3::new(0.0, -4.5, 0.6),
            pennant + DVec3::new(0.0, -4.5, 0.4),
        ],
        stripe_blink(RED),
    );
    // Robur's flag on a staff raked back over the stern: black, dotted
    // with gold stars, a golden sun in its centre, on both faces.
    let foot = DVec3::new(0.0, -half * 0.86, 0.0);
    let top = foot + DVec3::new(0.0, -2.0, 7.5);
    m.wire(foot, top, 0.15, 0.0);
    let (long, high) = (5.0, 3.5);
    let corner = |y: f64, z: f64| top + DVec3::new(0.0, -y, -z);
    m.quad([
        corner(0.0, 0.0),
        corner(long, 0.0),
        corner(long, high),
        corner(0.0, high),
    ]);
    let gold = stripe_blink(OCHRE);
    let centre = corner(long / 2.0, high / 2.0);
    for side in [-1.0, 1.0] {
        let face = centre + DVec3::new(side * 0.03, 0.0, 0.0);
        disc(&mut m, face, DVec3::Y, DVec3::Z, 0.5, 16, gold);
        // The sun's sixteen rays.
        for r in 0..16 {
            let a = f64::from(r) * TAU / 16.0;
            let dir = DVec3::new(0.0, a.cos(), a.sin());
            let across = DVec3::new(0.0, -a.sin(), a.cos()) * 0.1;
            m.tri_blink(
                face + dir * 0.58 + across,
                face + dir * 1.05,
                face + dir * 0.58 - across,
                gold,
            );
        }
        // A ring of stars round it.
        for k in 0..FLAG_STARS {
            let a = f64::from(k) * TAU / f64::from(FLAG_STARS);
            let at = face + DVec3::new(0.0, 1.95 * a.cos(), 1.35 * a.sin());
            star(&mut m, at, 0.2, gold);
        }
    }
    // The propellers, fore and aft, on short shafts.
    for (end, dir) in [(half, 1.0), (-half, -1.0)] {
        let hub = DVec3::new(0.0, end + dir * 1.6, -depth * 0.25);
        m.wire(
            DVec3::new(0.0, end - dir * 0.5, -depth * 0.25),
            hub,
            0.2,
            0.0,
        );
        propeller(&mut m, hub, 2.6, turn * 0.5 * dir);
    }
    let lanterns = vec![
        DVec3::new(0.0, half * 0.9, 0.6),
        DVec3::new(0.0, -half * 0.9, 0.6),
    ];
    (m.finish(), lanterns)
}

/// The searchlight's beam, from a lamp under the bow forward and down,
/// square in section, widening and fading out: shown only after sunset,
/// in the Cartoon look, like the lighthouse's beam.
pub(super) fn searchlight() -> MeshData {
    let mut data = MeshData::default();
    let lamp = DVec3::new(0.0, LENGTH / 2.0 + 0.5, -LENGTH * 0.07 * 0.3);
    let dir = DVec3::new(0.0, SEARCH_DIP.cos(), -SEARCH_DIP.sin());
    let up = DVec3::X.cross(dir).normalize();
    let vertex = |p: DVec3, alpha: f32| Vertex {
        pos: [p.x as f32, p.y as f32, p.z as f32],
        shade: 1.0,
        alpha,
        fade: 0.0,
        bulge: 0.0,
        blink: BEAM_BLINK,
        id: 0,
    };
    let corner = |r: f64, k: usize| {
        let w = SEARCH_NEAR + (SEARCH_FAR - SEARCH_NEAR) * r / SEARCH_LENGTH;
        let (x, z) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][k];
        lamp + dir * r + (DVec3::X * x + up * z) * w
    };
    let stops = [
        (0.0, SEARCH_ALPHA.0),
        (SEARCH_KNEE * SEARCH_LENGTH, SEARCH_ALPHA.1),
        (SEARCH_LENGTH, 0.0),
    ];
    for pair in stops.windows(2) {
        let ((r0, a0), (r1, a1)) = (pair[0], pair[1]);
        for k in 0..4 {
            let j = (k + 1) % 4;
            let (a, b) = (vertex(corner(r0, k), a0), vertex(corner(r0, j), a0));
            let (c, d) = (vertex(corner(r1, j), a1), vertex(corner(r1, k), a1));
            data.vertices.extend([a, b, c, a, c, d]);
        }
    }
    data
}

/// A flat five-pointed star of `radius` about `centre`, upright in the
/// plane x = const, painted `blink`.
fn star(m: &mut Mesh, centre: DVec3, radius: f64, blink: f32) {
    let at = |k: u32| {
        let a = PI / 2.0 + f64::from(k) * PI / 5.0;
        let r = if k.is_multiple_of(2) {
            radius
        } else {
            radius * 0.4
        };
        centre + DVec3::new(0.0, a.cos() * r, a.sin() * r)
    };
    for k in 0..10 {
        m.tri_blink(centre, at(k), at(k + 1), blink);
    }
}

/// A flat round disc of `radius` about `centre` in the plane of `u` and
/// `v`, `sides` round, painted `blink`.
fn disc(m: &mut Mesh, centre: DVec3, u: DVec3, v: DVec3, radius: f64, sides: u32, blink: f32) {
    let at = |k: u32| {
        let a = f64::from(k) * TAU / f64::from(sides);
        centre + (u * a.cos() + v * a.sin()) * radius
    };
    for k in 0..sides {
        m.tri_blink(centre, at(k), at(k + 1), blink);
    }
}

/// A lift screw at `hub`: `blades` thin blades of `radius` turning in the
/// horizontal plane, at `angle`.
fn screw(m: &mut Mesh, hub: DVec3, radius: f64, blades: usize, angle: f64) {
    for b in 0..blades {
        let a = angle + b as f64 / blades as f64 * TAU;
        let along = DVec3::new(a.cos(), a.sin(), 0.0);
        let across = DVec3::new(-a.sin(), a.cos(), 0.0) * 0.18;
        let tip = hub + along * radius;
        m.quad([
            hub - across * 0.5,
            hub + across * 0.5,
            tip + across,
            tip - across,
        ]);
    }
}

/// A four-bladed propeller at `hub` turning in the plane across the hull,
/// at `angle`.
fn propeller(m: &mut Mesh, hub: DVec3, radius: f64, angle: f64) {
    for b in 0..4 {
        let a = angle + f64::from(b) / 4.0 * TAU;
        let along = DVec3::new(a.cos(), 0.0, a.sin());
        let across = DVec3::new(-a.sin(), 0.0, a.cos()) * 0.45;
        let tip = hub + along * radius;
        m.quad([
            hub - across * 0.3,
            hub + across * 0.3,
            tip + across,
            tip - across * 0.6,
        ]);
    }
}

/// Where and when the Albatross flies: round its way, a smoothed line
/// beside the railway, the other way from the viewer.
#[derive(Debug, Clone)]
pub(super) struct Albatross {
    /// Its way round the loop, closed, at about `WAY_STEP` spacing, with
    /// the distance along it to each point (the last the whole way round).
    way: Vec<DVec2>,
    lengths: Vec<f64>,
    speed: f64,
    /// Where on its way it is at time 0, metres.
    start: f64,
    /// The phases of the sway of its height.
    phase: f64,
}

impl Albatross {
    /// Round the loop `road`, the same for the same `seed`.
    pub(super) fn new(road: &Road, seed: u64) -> Albatross {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0xA1BA);
        let length = road.length().max(1.0);
        let n = ((length / WAY_STEP) as usize).max(16);
        let side = if rng.bool() { 1.0 } else { -1.0 };
        let sway = rng.f64() * TAU;
        // The side it keeps: `side` outside the stretch between its two
        // crossings, the other inside it, turning over smoothly.
        let first = range(&mut rng, FIRST_CROSS);
        let second = first + range(&mut rng, CROSS_APART);
        let span = CROSS_SPAN / length;
        let over = |t: f64, at: f64| {
            let x = ((t - at) / span + 0.5).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let raw: Vec<DVec2> = (0..n)
            .map(|i| {
                let t = i as f64 / n as f64;
                let k = 0.5 + 0.5 * (t * length / SWAY * TAU + sway).sin();
                let offset = OFFSET.0 + (OFFSET.1 - OFFSET.0) * k;
                let keep = side * (1.0 - 2.0 * (over(t, first) - over(t, second)));
                road.point(t) + road.normal(t) * keep * offset
            })
            .collect();
        // A moving average round the loop, twice, smooths the bends.
        let w = ((SMOOTH / WAY_STEP) as usize).max(1);
        let smooth = |pts: &[DVec2]| -> Vec<DVec2> {
            (0..n)
                .map(|i| {
                    let sum: DVec2 = (0..=2 * w).map(|k| pts[(i + n + k - w) % n]).sum();
                    sum / (2 * w + 1) as f64
                })
                .collect()
        };
        let way = smooth(&smooth(&raw));
        let mut lengths = Vec::with_capacity(n + 1);
        lengths.push(0.0);
        for i in 0..n {
            let last = lengths[i];
            lengths.push(last + way[i].distance(way[(i + 1) % n]));
        }
        let total = lengths[n];
        Albatross {
            way,
            lengths,
            speed: range(&mut rng, SPEED),
            start: rng.f64() * total,
            phase: rng.f64() * TAU,
        }
    }

    /// Where it is `s` metres round its way (any real; wraps), and its
    /// heading flying backwards round it.
    fn place(&self, s: f64) -> (DVec2, f64) {
        let n = self.way.len();
        let s = s.rem_euclid(self.lengths[n]);
        let i = self.lengths.partition_point(|&l| l <= s).clamp(1, n) - 1;
        let (a, b) = (self.way[i], self.way[(i + 1) % n]);
        let k = ((s - self.lengths[i]) / (self.lengths[i + 1] - self.lengths[i]).max(1e-9))
            .clamp(0.0, 1.0);
        (a.lerp(b, k), (a - b).to_angle())
    }

    /// Where it is at `time` (position, heading, height, bank) and which
    /// drawing of its screws to show.
    pub(super) fn at(&self, time: f64) -> (DVec2, f64, f64, f64, usize) {
        // Against the viewer: backwards round its way.
        let s = self.start - self.speed * time;
        let (at, heading) = self.place(s);
        // How fast its heading turns per metre flown (left positive), and
        // the bank into that turn: left wing down for a left turn.
        let ahead = self.place(s - TURN_SPAN / 2.0).1;
        let behind = self.place(s + TURN_SPAN / 2.0).1;
        let turn = (ahead - behind + PI).rem_euclid(TAU) - PI;
        let bank = (BANK_GAIN * self.speed * self.speed * turn / TURN_SPAN / GRAVITY)
            .atan()
            .clamp(-BANK_MAX, BANK_MAX);
        let rise = 0.5 + 0.5 * (s / SWAY * TAU * 0.7 + self.phase).sin();
        let height = HEIGHT.0 + (HEIGHT.1 - HEIGHT.0) * rise + 2.0 * (time * 0.4).sin();
        let frame = (time * FRAME_RATE) as usize % FRAMES;
        (at, heading, height, -bank, frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn railway() -> Road {
        let level = crate::level::Level::parse(include_str!("../../../../levels/TrainTracks.html"))
            .unwrap();
        level.model(1).unwrap().main_road().clone()
    }

    #[test]
    fn it_flies_round_beside_the_railway_crosses_it_and_meets_the_viewer() {
        let road = railway();
        let line = crate::shapes::Line::new(&road);
        let nearest = road.approximate(2000);
        let length = road.length();
        let my_speed = 18.8;
        let a = Albatross::new(&road, 3);
        let (mut meetings, mut crossings) = (0, 0);
        let (mut near, mut was_left) = (false, None);
        let mut most_bank: f64 = 0.0;
        let mut frames = std::collections::HashSet::new();
        let mut before: Option<DVec2> = None;
        for k in 0..12_000 {
            let t = f64::from(k) * 0.1;
            let viewer = road.point((my_speed * t / length).rem_euclid(1.0));
            let (at, _, height, roll, frame) = a.at(t);
            frames.insert(frame);
            assert!((40.0..90.0).contains(&height), "{height:.0} m up");
            assert!(roll.abs() <= BANK_MAX + 1e-9);
            most_bank = most_bank.max(roll.abs());
            let off = line.distance(at);
            assert!(off < 260.0, "{off:.0} m off the track");
            // Smooth flight: no jumps.
            if let Some(b) = before {
                assert!(at.distance(b) < SPEED.1 * 0.1 * 1.5);
            }
            before = Some(at);
            // Which side of the track it is on, once clear of it.
            let u = nearest.nearest(at);
            if off > 40.0 {
                let left = road.normal(u).dot(at - road.point(u)) > 0.0;
                if was_left.is_some_and(|w| w != left) {
                    crossings += 1;
                }
                was_left = Some(left);
            }
            let close = at.distance(viewer) < 260.0;
            if close && !near {
                meetings += 1;
            }
            near = close;
        }
        // Twenty minutes on a 5 km loop: it passes close by again and
        // again, crosses over the railway, and banks into its turns.
        assert!(meetings >= 5, "{meetings} meetings");
        assert!(crossings >= 4, "{crossings} crossings");
        assert!(most_bank > 0.15, "banks at most {most_bank:.2}");
        assert_eq!(frames.len(), FRAMES, "the screws turn");
    }

    #[test]
    fn its_screws_turn_from_one_drawing_to_the_next() {
        let (a, lanterns) = model(0);
        let (b, _) = model(1);
        assert_eq!(a.vertices.len(), b.vertices.len());
        assert!(
            a.vertices
                .iter()
                .zip(&b.vertices)
                .any(|(p, q)| p.pos != q.pos)
        );
        assert!(a.vertices.iter().any(|v| v.blink == WINDOW_BLINK));
        for paint in [AZURE, RED] {
            assert!(a.vertices.iter().any(|v| v.blink == stripe_blink(paint)));
        }
        assert!(a.vertices.iter().any(|v| v.blink == PORTHOLE_BLINK));
        assert_eq!(lanterns.len(), 2);
    }

    #[test]
    fn its_searchlight_shines_forward_and_down_and_fades() {
        let beam = searchlight();
        assert!(!beam.vertices.is_empty());
        assert!(beam.vertices.iter().all(|v| v.blink == BEAM_BLINK));
        for v in &beam.vertices {
            // Never within 5 m of the ground at the lowest flying height
            // (less its 2 m bob).
            assert!(f64::from(v.pos[2]) > -(HEIGHT.0 - 2.0 - 5.0));
            if v.alpha == 0.0 {
                // The far end: ahead of the bow and below the hull.
                assert!(v.pos[1] > LENGTH as f32 && v.pos[2] < -20.0);
            } else {
                assert!(v.pos[1] >= (LENGTH / 2.0) as f32);
            }
        }
    }
}
