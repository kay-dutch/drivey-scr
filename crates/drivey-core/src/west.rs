//! Wild west scenery for the railway level: buttes, spires and long table
//! mesas on the horizon, saguaro cacti beside the line, and a small town
//! by it: a station on a platform with a water tower, a short row of
//! false-front shops and a wind pump.
//!
//! Everything is one shade per kind, a silhouette like the train; the
//! windows carry [`WINDOW_BLINK`], so they glow warm after sunset in the
//! silhouette looks, and the town's oil lanterns are lit then too.  The
//! level is flat (no elevation profile), so all of it stands on the
//! ground plane.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use crate::level::Level;
use crate::mesh::{MeshData, Star, StarKind, Vertex};
use crate::road::Road;
use crate::train::{self, WINDOW_BLINK};

/// Whether `level` gets the scenery (the railway level).
pub fn runs_on(level: &Level) -> bool {
    train::runs_on(level)
}

/// Shades through the palette: near rock, far rock (paler with distance),
/// cacti, and the towns (as dark as the train).
const ROCK_SHADE: f64 = 0.3;
const FAR_ROCK_SHADE: f64 = 0.38;
const CACTUS_SHADE: f64 = 0.12;
const TOWN_SHADE: f64 = 0.07;

/// Nothing taller than this stands within [`CLOUD_REACH`] metres of the
/// origin, where the level's cloud discs float.
const CLOUD_FLOOR: f64 = 170.0;
const CLOUD_REACH: f64 = 2100.0;

/// The scenery's pieces and its lights.
#[derive(Debug, Clone, Default)]
pub struct Scenery {
    /// Each piece its own mesh (the blueprint look outlines every piece).
    pub meshes: Vec<MeshData>,
    /// The towns' lanterns, as [`StarKind::Lantern`] stars.
    pub lanterns: Vec<Star>,
}

/// The scenery for `road`, the same for the same `seed`.
pub fn scenery(road: &Road, seed: u64) -> Scenery {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0x3E57);
    let line = Line::new(road);
    let mut out = Vec::new();
    let mut lamps = Vec::new();
    rocks(&line, &mut rng, &mut out);
    telegraph(road, &mut out);
    let towns = towns(road, &mut town_rng(seed));
    for town in &towns {
        build_town(town, &mut rng, &mut out, &mut lamps);
    }
    cacti(road, &line, &towns, &mut rng, &mut out);
    Scenery {
        meshes: out,
        lanterns: lamps.into_iter().map(lantern).collect(),
    }
}

/// How wide a lantern's glow is, metres (its flame is about a fifth of
/// that).
const LANTERN_SIZE: f32 = 2.6;

/// A lantern's light at `p`.
fn lantern(p: DVec3) -> Star {
    let seed = (p.x * 0.731 + p.y * 1.177).rem_euclid(1.0) as f32 * 1000.0;
    Star {
        pos: p.as_vec3().to_array(),
        size: LANTERN_SIZE,
        shade: 1.0,
        fade: 0.0,
        alpha: 1.0,
        kind: StarKind::Lantern as u8 as f32,
        angle: 0.0,
        seed,
        pad: [0.0; 2],
    }
}

/// A lantern's case around its light at `p`, hanging from `hook` above
/// it: a small dark box on a short rod.
fn lantern_case(m: &mut Mesh, p: DVec3, hook: DVec3) {
    m.tube(p + DVec3::Z * 0.2, hook, 0.02, 4, false);
    m.tube(p - DVec3::Z * 0.2, p + DVec3::Z * 0.2, 0.06, 4, false);
}

/// The road's centre line sampled every few metres, for distances to it.
struct Line {
    points: Vec<DVec2>,
}

impl Line {
    const STEP: f64 = 8.0;

    fn new(road: &Road) -> Line {
        Line::with_step(road, Self::STEP)
    }

    fn with_step(road: &Road, step: f64) -> Line {
        let n = (road.length() / step).ceil().max(8.0) as usize;
        Line {
            points: (0..n).map(|i| road.point(i as f64 / n as f64)).collect(),
        }
    }

    /// Metres from `p` to the nearest sample (within half a step of the
    /// true distance).
    fn distance(&self, p: DVec2) -> f64 {
        self.points
            .iter()
            .map(|q| q.distance_squared(p))
            .fold(f64::INFINITY, f64::min)
            .sqrt()
    }
}

/// Triangles of one shade.
struct Mesh {
    data: MeshData,
    shade: f32,
}

impl Mesh {
    fn new(shade: f64) -> Mesh {
        Mesh {
            data: MeshData::default(),
            shade: shade as f32,
        }
    }

    fn vertex(&self, p: DVec3, blink: f32) -> Vertex {
        Vertex {
            pos: [p.x as f32, p.y as f32, p.z as f32],
            shade: self.shade,
            alpha: 1.0,
            fade: 0.0,
            bulge: 0.0,
            blink,
            id: 0,
        }
    }

    fn tri(&mut self, a: DVec3, b: DVec3, c: DVec3) {
        let v = [
            self.vertex(a, 0.0),
            self.vertex(b, 0.0),
            self.vertex(c, 0.0),
        ];
        self.data.vertices.extend(v);
    }

    fn quad_blink(&mut self, q: [DVec3; 4], blink: f32) {
        let v = q.map(|p| self.vertex(p, blink));
        self.data
            .vertices
            .extend([v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    fn quad(&mut self, q: [DVec3; 4]) {
        self.quad_blink(q, 0.0);
    }

    /// A fan over the closed outline `ring` from its centroid.
    fn cap(&mut self, ring: &[DVec3]) {
        let c = ring.iter().copied().sum::<DVec3>() / ring.len() as f64;
        for i in 0..ring.len() {
            self.tri(c, ring[i], ring[(i + 1) % ring.len()]);
        }
    }

    /// Bands between consecutive closed rings of the same length, capped
    /// at the top.
    fn rings(&mut self, rings: &[Vec<DVec3>]) {
        for pair in rings.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            for i in 0..a.len() {
                let j = (i + 1) % a.len();
                self.quad([a[i], a[j], b[j], b[i]]);
            }
        }
        if let Some(top) = rings.last() {
            self.cap(top);
        }
    }

    /// A closed tube of `radius` from `a` to `b`, `sides` round, its far
    /// end rounded off when `dome`.
    fn tube(&mut self, a: DVec3, b: DVec3, radius: f64, sides: usize, dome: bool) {
        let axis = (b - a).normalize_or(DVec3::Z);
        let side = if axis.z.abs() > 0.9 {
            DVec3::X
        } else {
            DVec3::Z
        };
        let u = axis.cross(side).normalize();
        let w = axis.cross(u);
        let ring = |at: DVec3, r: f64| -> Vec<DVec3> {
            (0..sides)
                .map(|i| {
                    let t = i as f64 / sides as f64 * TAU;
                    at + (u * t.cos() + w * t.sin()) * r
                })
                .collect()
        };
        let bottom = ring(a, radius);
        self.cap(&bottom);
        let mut rings = vec![bottom, ring(b, radius)];
        if dome {
            rings.push(ring(b + axis * radius * 0.55, radius * 0.7));
            rings.push(ring(b + axis * radius * 0.85, radius * 0.3));
        }
        self.rings(&rings);
    }

    /// A wire from `a` to `b`, `thickness` square in section, sagging
    /// `sag` metres in the middle.  Its top and bottom carry the bulge
    /// (see [`Vertex::bulge`]), as the level's wires do, so it stays
    /// about a pixel thick far off instead of breaking up.
    fn wire(&mut self, a: DVec3, b: DVec3, thickness: f64, sag: f64) {
        const SEGMENTS: usize = 8;
        let side = (b - a).cross(DVec3::Z).normalize_or(DVec3::X) * thickness / 2.0;
        let up = DVec3::Z * thickness / 2.0;
        let at = |i: usize| {
            let t = i as f64 / SEGMENTS as f64;
            a.lerp(b, t) - DVec3::Z * sag * 4.0 * t * (1.0 - t)
        };
        let corner = |p: DVec3, s: f64, top: bool| Vertex {
            bulge: if top { 1.0 } else { -1.0 },
            ..self.vertex(p + side * s + if top { up } else { -up }, 0.0)
        };
        let mut vertices = Vec::with_capacity(SEGMENTS * 24);
        for i in 0..SEGMENTS {
            let (p, q) = (at(i), at(i + 1));
            // Top, bottom and the two sides, corner by corner round the
            // section.
            let ring = |c: DVec3| {
                [
                    corner(c, -1.0, true),
                    corner(c, 1.0, true),
                    corner(c, 1.0, false),
                    corner(c, -1.0, false),
                ]
            };
            let (r0, r1) = (ring(p), ring(q));
            for k in 0..4 {
                let j = (k + 1) % 4;
                vertices.extend([r0[k], r0[j], r1[j], r0[k], r1[j], r1[k]]);
            }
        }
        self.data.vertices.extend(vertices);
    }

    /// A tube along `path` (points with their radii) that bends in one
    /// plane, `across` being square to that plane; capped at the start,
    /// and rounded off at the end when `dome`.
    fn sweep(&mut self, path: &[(DVec3, f64)], across: DVec3, sides: usize, dome: bool) {
        let n = path.len();
        let tangent = |i: usize| {
            let (a, b) = (path[i.saturating_sub(1)].0, path[(i + 1).min(n - 1)].0);
            (b - a).normalize_or(DVec3::Z)
        };
        let ring = |at: DVec3, along: DVec3, r: f64| -> Vec<DVec3> {
            let w = along.cross(across).normalize_or(DVec3::Y);
            (0..sides)
                .map(|i| {
                    let t = i as f64 / sides as f64 * TAU;
                    at + (across * t.cos() + w * t.sin()) * r
                })
                .collect()
        };
        let mut rings: Vec<Vec<DVec3>> = (0..n)
            .map(|i| ring(path[i].0, tangent(i), path[i].1))
            .collect();
        self.cap(&rings[0]);
        if dome {
            let (end, r) = path[n - 1];
            let along = tangent(n - 1);
            for (up, k) in [(0.3, 0.92), (0.6, 0.75), (0.85, 0.45)] {
                rings.push(ring(end + along * r * up, along, r * k));
            }
        }
        self.rings(&rings);
    }

    fn finish(self) -> MeshData {
        self.data
    }
}

/// Coordinates that follow the line from a place `s` metres along the
/// road: `u` metres further along it, `v` metres off its centre line to
/// the left, `z` up.  A town built in them bends with the track, so a
/// platform stays beside it on a curve.
#[derive(Debug, Clone, Copy)]
struct Frame<'a> {
    road: &'a Road,
    s: f64,
}

impl Space for Frame<'_> {
    fn at(&self, u: f64, v: f64, z: f64) -> DVec3 {
        let t = (self.s + u) / self.road.length();
        (self.road.point(t) + self.road.normal(t) * v).extend(z)
    }
}

/// A shop's lot on a town's main street, which runs away from the line:
/// `u` along the street (metres from the line), `v` back from it, the
/// front at `v = 0`.
#[derive(Debug, Clone, Copy)]
struct Lot<'a> {
    frame: Frame<'a>,
    /// Where the fronts stand, metres along the line in the town's frame.
    front: f64,
    /// +1 when the lot runs back along the line's direction, −1 against.
    back: f64,
}

impl Space for Lot<'_> {
    fn at(&self, u: f64, v: f64, z: f64) -> DVec3 {
        self.frame.at(self.front + self.back * v, u, z)
    }
}

/// Coordinates to build in: `u` and `v` across the ground, `z` up.
trait Space {
    fn at(&self, u: f64, v: f64, z: f64) -> DVec3;

    /// A box from `(u0, v0, z0)` to `(u1, v1, z1)` in the frame.
    fn slab(&self, m: &mut Mesh, (u0, u1): (f64, f64), (v0, v1): (f64, f64), (z0, z1): (f64, f64)) {
        let face = |z| {
            vec![
                self.at(u0, v0, z),
                self.at(u1, v0, z),
                self.at(u1, v1, z),
                self.at(u0, v1, z),
            ]
        };
        let bottom = face(z0);
        m.cap(&bottom);
        m.rings(&[bottom, face(z1)]);
    }

    /// A window on the face `v` of a building, from `u0` to `u1` and
    /// `z0` to `z1`.
    fn window(&self, m: &mut Mesh, (u0, u1): (f64, f64), v: f64, (z0, z1): (f64, f64)) {
        m.quad_blink(
            [
                self.at(u0, v, z0),
                self.at(u1, v, z0),
                self.at(u1, v, z1),
                self.at(u0, v, z1),
            ],
            WINDOW_BLINK,
        );
    }

    /// The outline `poly` in the (u, z) plane, star-shaped from `centre`,
    /// made a slab from `v0` to `v1`.
    fn extrude(&self, m: &mut Mesh, poly: &[(f64, f64)], centre: (f64, f64), (v0, v1): (f64, f64)) {
        for v in [v0, v1] {
            let c = self.at(centre.0, v, centre.1);
            for i in 0..poly.len() {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                m.tri(c, self.at(a.0, v, a.1), self.at(b.0, v, b.1));
            }
        }
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            m.quad([
                self.at(a.0, v0, a.1),
                self.at(b.0, v0, b.1),
                self.at(b.0, v1, b.1),
                self.at(a.0, v1, a.1),
            ]);
        }
    }
}

fn range(rng: &mut fastrand::Rng, (lo, hi): (f64, f64)) -> f64 {
    lo + (hi - lo) * rng.f64()
}

// ---------------------------------------------------------------- rocks

/// A rock's profile: (height fraction, footprint scale) from the ground
/// up.  Buttes and mesas stand as sheer cliffs on a concave skirt of
/// scree; spires taper.
const BUTTE: &[(f64, f64)] = &[
    (0.0, 2.3),
    (0.1, 1.7),
    (0.22, 1.3),
    (0.34, 1.08),
    (0.38, 1.0),
    (0.96, 0.95),
    (1.0, 0.9),
];
const MESA: &[(f64, f64)] = &[
    (0.0, 1.9),
    (0.14, 1.4),
    (0.28, 1.1),
    (0.34, 1.0),
    (0.97, 0.97),
    (1.0, 0.94),
];
const SPIRE: &[(f64, f64)] = &[
    (0.0, 2.2),
    (0.15, 1.3),
    (0.3, 1.0),
    (0.85, 0.85),
    (0.95, 0.7),
    (1.0, 0.45),
];

/// A rock formation round `centre`: a footprint `radius` across (at the
/// cliff foot), stretched `stretch` times along `angle`, `height` tall,
/// with `profile`, rough at `corners` points round.
#[allow(clippy::too_many_arguments)]
fn rock(
    rng: &mut fastrand::Rng,
    centre: DVec2,
    radius: f64,
    stretch: f64,
    angle: f64,
    height: f64,
    profile: &[(f64, f64)],
    corners: usize,
    shade: f64,
) -> MeshData {
    let (c, s) = (angle.cos(), angle.sin());
    let footprint: Vec<DVec2> = (0..corners)
        .map(|i| {
            let t = (i as f64 + 0.3 * (rng.f64() - 0.5)) / corners as f64 * TAU;
            let r = radius * (0.8 + 0.4 * rng.f64());
            let p = DVec2::new(t.cos() * r * stretch, t.sin() * r);
            DVec2::new(p.x * c - p.y * s, p.x * s + p.y * c)
        })
        .collect();
    let rings: Vec<Vec<DVec3>> = profile
        .iter()
        .map(|&(z, k)| {
            footprint
                .iter()
                .map(|p| {
                    let k = k * (1.0 + 0.04 * (rng.f64() - 0.5));
                    (centre + *p * k).extend(z * height)
                })
                .collect()
        })
        .collect();
    let mut m = Mesh::new(shade);
    m.rings(&rings);
    m.finish()
}

/// `height`, lowered under the clouds when `centre` is among them.
fn under_clouds(centre: DVec2, height: f64) -> f64 {
    if centre.length() < CLOUD_REACH {
        height.min(CLOUD_FLOOR)
    } else {
        height
    }
}

/// Buttes (some with a spire beside them), lone spires and long table
/// mesas, well away from the line and each other.
fn rocks(line: &Line, rng: &mut fastrand::Rng, out: &mut Vec<MeshData>) {
    // (centre, footprint radius with its skirt) of those placed.
    let mut placed: Vec<(DVec2, f64)> = Vec::new();
    let mut spot = |rng: &mut fastrand::Rng, from: (f64, f64), clear: f64, reach: f64| {
        for _ in 0..60 {
            let a = rng.f64() * TAU;
            let p = DVec2::from_angle(a) * range(rng, from);
            let free = placed.iter().all(|&(q, r)| q.distance(p) > r + reach);
            if free && line.distance(p) > clear + reach {
                placed.push((p, reach));
                return Some(p);
            }
        }
        None
    };
    for _ in 0..12 {
        let radius = range(rng, (90.0, 220.0));
        let stretch = range(rng, (1.0, 1.8));
        let reach = radius * stretch * BUTTE[0].1;
        let Some(c) = spot(rng, (CLOUD_REACH + reach, 6000.0), 900.0, reach) else {
            continue;
        };
        let height = (radius * range(rng, (1.5, 2.2))).clamp(200.0, 450.0);
        let height = under_clouds(c, height);
        let angle = rng.f64() * TAU;
        out.push(rock(
            rng, c, radius, stretch, angle, height, BUTTE, 14, ROCK_SHADE,
        ));
        if rng.f64() < 0.4 {
            // A spire standing off one end, as at the "mittens".
            let side =
                DVec2::from_angle(angle) * radius * stretch * 1.15 * [1.0, -1.0][rng.usize(0..2)];
            let h = under_clouds(c + side, height * range(rng, (0.8, 1.0)));
            out.push(rock(
                rng,
                c + side,
                radius * 0.16,
                1.0,
                0.0,
                h,
                SPIRE,
                8,
                ROCK_SHADE,
            ));
        }
    }
    for _ in 0..4 {
        let radius = range(rng, (18.0, 35.0));
        let reach = radius * SPIRE[0].1;
        let Some(c) = spot(rng, (CLOUD_REACH + reach, 5000.0), 700.0, reach) else {
            continue;
        };
        let h = under_clouds(c, range(rng, (150.0, 320.0)));
        out.push(rock(rng, c, radius, 1.0, 0.0, h, SPIRE, 8, ROCK_SHADE));
    }
    for _ in 0..7 {
        let radius = range(rng, (150.0, 300.0));
        let stretch = range(rng, (3.0, 6.0));
        let reach = radius * stretch * MESA[0].1;
        let Some(c) = spot(rng, (5000.0, 10000.0), 1500.0, reach) else {
            continue;
        };
        let h = under_clouds(c, range(rng, (160.0, 320.0)));
        // Long side roughly facing the line.
        let angle = c.to_angle() + PI / 2.0 + range(rng, (-0.4, 0.4));
        out.push(rock(
            rng,
            c,
            radius,
            stretch,
            angle,
            h,
            MESA,
            20,
            FAR_ROCK_SHADE,
        ));
    }
}

// ---------------------------------------------------------------- cacti

/// A saguaro at `p` with `sides` round its stems: a tall trunk, a
/// little stouter in the middle, with a rounded top, and up to five arms.
/// Each arm leaves the trunk narrow, sweeps out in a smooth bend and
/// rises close beside it, nearly as thick, to a rounded tip.
fn saguaro(rng: &mut fastrand::Rng, p: DVec2, sides: usize) -> MeshData {
    let mut m = Mesh::new(CACTUS_SHADE);
    let height = range(rng, (4.0, 11.0));
    let r = 0.25 + height * 0.022;
    let trunk: Vec<(DVec3, f64)> = [
        (0.0, 0.92),
        (0.1, 1.0),
        (0.5, 1.04),
        (0.85, 1.0),
        (1.0, 0.95),
    ]
    .iter()
    .map(|&(k, f)| (p.extend(height * k), r * f))
    .collect();
    m.sweep(&trunk, DVec3::X, sides, true);
    // Young ones have no arms yet.
    let arms = if height < 5.0 {
        0
    } else {
        [0, 1, 1, 2, 2, 2, 3, 3, 4, 5][rng.usize(0..10)]
    };
    let mut turn = rng.f64() * TAU;
    for _ in 0..arms {
        turn += range(rng, (1.3, 3.6));
        let dir = DVec2::from_angle(turn).extend(0.0);
        let ra = r * range(rng, (0.75, 0.9));
        let z0 = height * range(rng, (0.38, 0.68));
        let bend = ra * range(rng, (1.6, 2.6));
        let top = (height * range(rng, (0.6, 0.92))).min(height - 0.5);
        if top < z0 + bend + 0.5 {
            continue;
        }
        let base = p.extend(z0);
        let x0 = r + 0.05;
        let mut path = vec![(base + dir * r * 0.3, ra * 0.7)];
        // A quarter circle from heading out to heading up, thickening
        // from the narrow joint.
        const STEPS: usize = 5;
        for i in 0..=STEPS {
            let k = i as f64 / STEPS as f64;
            let phi = k * PI / 2.0;
            let at = base + dir * (x0 + bend * phi.sin()) + DVec3::Z * bend * (1.0 - phi.cos());
            path.push((at, ra * (0.8 + 0.2 * k)));
        }
        path.push((base + dir * (x0 + bend) + DVec3::Z * (top - z0), ra));
        m.sweep(&path, dir.cross(DVec3::Z), sides, true);
    }
    m.finish()
}

/// How far right of the road the telegraph line runs, metres.
const TELEGRAPH: f64 = 26.0;
/// About how far apart its poles stand, metres: a whole number of spans
/// fits the loop, so the line closes without a short or long one.
const TELEGRAPH_SPAN: f64 = 50.0;
/// A pole's height and radius, metres.
const POLE: (f64, f64) = (7.3, 0.11);
/// The crossarm: half its length, its height (centre) and thickness.
const ARM: (f64, f64, f64) = (1.3, 6.9, 0.12);
/// The wires: how far out on the arm, thickness and sag between poles.
/// They lie on the arm's top: anything between would be too thin to see
/// from the track, and the wires would seem to float.
const WIRE: (f64, f64, f64) = (1.2, 0.04, 0.45);
const TELEGRAPH_SHADE: f64 = 0.1;

/// The telegraph line along the right of the road: a pole every
/// [`TELEGRAPH_SPAN`] or so, a crossarm through each, square to the
/// line, and two wires sagging from arm to arm.
fn telegraph(road: &Road, out: &mut Vec<MeshData>) {
    let n = (road.length() / TELEGRAPH_SPAN).round().max(3.0) as usize;
    let place = |i: usize| {
        let t = i as f64 / n as f64;
        let across = road.normal(t);
        (road.point(t) - across * TELEGRAPH, across)
    };
    for i in 0..n {
        let (p, across) = place(i);
        let (q, next_across) = place((i + 1) % n);
        let mut m = Mesh::new(TELEGRAPH_SHADE);
        m.tube(p.extend(0.0), p.extend(POLE.0), POLE.1, 6, false);
        let (half, arm_z, arm) = ARM;
        // A square beam with a flat top for the wires to lie on.
        let along = across.perp() * arm / 2.0;
        let face = |z: f64| -> Vec<DVec3> {
            [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .iter()
                .map(|&(a, b)| (p + across * half * a + along * b).extend(z))
                .collect()
        };
        let bottom = face(arm_z - arm / 2.0);
        m.cap(&bottom);
        m.rings(&[bottom, face(arm_z + arm / 2.0)]);
        let (out_on_arm, thickness, sag) = WIRE;
        let wire_z = arm_z + (arm + thickness) / 2.0;
        for k in [-1.0, 1.0] {
            let from = (p + across * out_on_arm * k).extend(wire_z);
            let to = (q + next_across * out_on_arm * k).extend(wire_z);
            m.wire(from, to, thickness, sag);
        }
        out.push(m.finish());
    }
}

/// How far from the line the nearest cacti stand, metres: the ground
/// beside the track and the telegraph line stays open.
const CACTUS_CLEAR: f64 = 40.0;

/// Saguaros, thickest near the open strip by the line and thinning out,
/// clear of the towns.
fn cacti(
    road: &Road,
    line: &Line,
    towns: &[Town<'_>],
    rng: &mut fastrand::Rng,
    out: &mut Vec<MeshData>,
) {
    for (count, near, far) in [(240, CACTUS_CLEAR, 360.0), (120, 360.0, 1200.0)] {
        for _ in 0..count {
            let t = rng.f64();
            let side = [1.0, -1.0][rng.usize(0..2)];
            let off = near + (far - near) * rng.f64().powf(1.6);
            let p = road.point(t) + road.normal(t) * off * side;
            let in_town = towns.iter().any(|town| town.covers(p));
            if in_town || line.distance(p) < CACTUS_CLEAR {
                continue;
            }
            // Far off, fewer sides do.
            let sides = if off < near + 60.0 && near < 100.0 {
                9
            } else {
                6
            };
            out.push(saguaro(rng, p, sides));
        }
    }
}

// ---------------------------------------------------------------- towns

/// A town by the line, on its left (the telegraph line runs on the
/// right).
#[derive(Debug, Clone, Copy)]
struct Town<'a> {
    frame: Frame<'a>,
}

impl Town<'_> {
    /// Whether `p` is on the town's ground: within [`Self::REACH`] metres
    /// of its middle, some way back from the line.
    const REACH: f64 = 105.0;

    fn covers(&self, p: DVec2) -> bool {
        self.frame.at(0.0, 30.0, 0.0).truncate().distance(p) < Self::REACH
    }
}

/// The towns' own random numbers, so that [`town_places`] finds them
/// without building the rest.
fn town_rng(seed: u64) -> fastrand::Rng {
    fastrand::Rng::with_seed(seed ^ 0x70E5)
}

/// Where the towns of the scenery for `road` and `seed` stand, metres
/// along the road: each reaches [`TOWN_REACH`] back and on from there.
pub fn town_places(road: &Road, seed: u64) -> Vec<f64> {
    towns(road, &mut town_rng(seed))
        .iter()
        .map(|town| town.frame.s)
        .collect()
}

/// How far a town reaches along the line from its place, metres: from
/// the water tower back to the wind pump on.
pub const TOWN_REACH: (f64, f64) = (35.0, 60.0);

/// How much the line may turn, radians, over a town's length of
/// [`TOWN_SPAN`] metres: on a tight bend the shops back from the line
/// would crowd together on its inside.
const TOWN_TURN: f64 = 0.2;
const TOWN_SPAN: f64 = 150.0;

/// How many towns stand on the loop, evenly spaced round it.
const TOWNS: usize = 1;

/// [`TOWNS`] towns evenly round the loop, each where the line runs nearly
/// straight.
fn towns<'a>(road: &'a Road, rng: &mut fastrand::Rng) -> Vec<Town<'a>> {
    let length = road.length();
    let straight = |s: f64| {
        let a = road.tangent((s - TOWN_SPAN / 2.0) / length);
        let b = road.tangent((s + TOWN_SPAN / 2.0) / length);
        a.angle_to(b).abs() < TOWN_TURN
    };
    let first = rng.f64() * length;
    let mut towns: Vec<Town> = Vec::new();
    for k in 0..TOWNS {
        let wanted = first + k as f64 * length / TOWNS as f64;
        // The straight spot nearest to where it should be, within a
        // quarter of the loop.
        let found = (0..(length / 40.0) as usize)
            .flat_map(|i| [wanted + i as f64 * 10.0, wanted - i as f64 * 10.0])
            .find(|&s| straight(s));
        if let Some(s) = found {
            towns.push(Town {
                frame: Frame {
                    road,
                    s: s.rem_euclid(length),
                },
            });
        }
    }
    let at: Vec<_> = towns.iter().map(|t| t.frame.s).collect();
    tracing::debug!(?at, "towns, metres along the road");
    towns
}

/// Where the station platform starts, metres from the centre line: just
/// clear of a train on the near track.
const PLATFORM: (f64, f64) = (4.6, 8.6);
/// How many shops line the street (with the station, 5 to 7 buildings).
const SHOPS: (usize, usize) = (4, 6);

fn build_town(
    town: &Town<'_>,
    rng: &mut fastrand::Rng,
    out: &mut Vec<MeshData>,
    lamps: &mut Vec<DVec3>,
) {
    let f = town.frame;
    station(&f, out, lamps);
    water_tower(&f, out);
    // The main street leaves the line just past the station, at right
    // angles, with the shops in a row on its far side, facing a camera
    // coming along the line (a row on the near side would show it its
    // backs and hide them).
    let lot = Lot {
        frame: f,
        front: STREET + STREET_HALF_WIDTH,
        back: 1.0,
    };
    let mut u = range(rng, (16.0, 20.0));
    for _ in 0..rng.usize(SHOPS.0..=SHOPS.1) {
        let w = range(rng, (7.0, 11.0));
        shop(&lot, rng, (u, u + w), out, lamps);
        u += w + [0.0, 1.0, 2.5, 4.0][rng.usize(0..4)];
    }
    wind_pump(&f, STREET + 32.0, 14.0, out);
}

/// Where the main street runs, metres along the line from the town's
/// middle, and half its width between the shop fronts.
const STREET: f64 = 22.0;
const STREET_HALF_WIDTH: f64 = 7.0;

/// The station: a gabled depot behind the platform, a canopy on posts
/// over it with a name board, lanterns under the canopy and on lamp posts
/// towards the platform's ends.
fn station(f: &Frame<'_>, out: &mut Vec<MeshData>, lamps: &mut Vec<DVec3>) {
    let mut m = Mesh::new(TOWN_SHADE);
    // In short sections, so that it follows the track round a bend.
    for i in 0..10 {
        let u = -25.0 + i as f64 * 5.0;
        f.slab(&mut m, (u, u + 5.0), PLATFORM, (0.0, 0.8));
    }
    let (v0, v1, wall) = (9.2, 16.0, 4.2);
    f.slab(&mut m, (-8.0, 8.0), (v0, v1), (0.0, wall));
    gable_along(
        f,
        &mut m,
        (-8.6, 8.6),
        (v0 - 0.6, v1 + 0.6),
        wall - 0.2,
        2.4,
    );
    f.slab(&mut m, (-10.0, 10.0), (5.4, v0), (3.4, 3.55));
    for u in [-9.0, -4.5, 0.0, 4.5, 9.0] {
        m.tube(f.at(u, 5.7, 0.8), f.at(u, 5.7, 3.4), 0.1, 6, false);
    }
    f.slab(&mut m, (-3.0, 3.0), (5.35, 5.45), (3.55, 4.3));
    for u in [-5.5, -2.5, 2.5, 5.5] {
        f.window(&mut m, (u - 0.55, u + 0.55), v0 - 0.03, (1.0, 2.4));
    }
    for u in [-6.75, 6.75] {
        let p = f.at(u, 6.4, 2.95);
        lantern_case(&mut m, p, f.at(u, 6.4, 3.4));
        lamps.push(p);
    }
    for u in [-19.0, 17.0] {
        let (foot, top) = (f.at(u, 6.0, 0.8), f.at(u, 6.0, 4.0));
        m.tube(foot, top, 0.08, 6, false);
        let arm = f.at(u, 5.4, 4.0);
        m.tube(top, arm, 0.04, 4, false);
        let p = f.at(u, 5.4, 3.55);
        lantern_case(&mut m, p, arm);
        lamps.push(p);
    }
    out.push(m.finish());
}

/// A gable roof over `u` by `v` with its ridge along `u`, eaves at
/// `eave` height, the ridge `rise` above them, closed at both ends.
fn gable_along(
    f: &Frame<'_>,
    m: &mut Mesh,
    (u0, u1): (f64, f64),
    (v0, v1): (f64, f64),
    eave: f64,
    rise: f64,
) {
    let vm = (v0 + v1) / 2.0;
    let ridge = eave + rise;
    m.quad([
        f.at(u0, v0, eave),
        f.at(u1, v0, eave),
        f.at(u1, vm, ridge),
        f.at(u0, vm, ridge),
    ]);
    m.quad([
        f.at(u0, vm, ridge),
        f.at(u1, vm, ridge),
        f.at(u1, v1, eave),
        f.at(u0, v1, eave),
    ]);
    for u in [u0, u1] {
        m.tri(f.at(u, v0, eave), f.at(u, vm, ridge), f.at(u, v1, eave));
    }
}

/// A water tower at the platform's end: a tank on four braced legs, a
/// conical roof and a spout towards the track.
fn water_tower(f: &Frame<'_>, out: &mut Vec<MeshData>) {
    let mut m = Mesh::new(TOWN_SHADE);
    let (u, v) = (-33.0, 7.5);
    let legs = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    let leg = |(a, b): (f64, f64), z: f64| {
        let k = 2.4 - 0.5 * z / 7.2;
        f.at(u + a * k, v + b * k, z)
    };
    for &l in &legs {
        m.tube(leg(l, 0.0), leg(l, 7.2), 0.15, 6, false);
    }
    for z in [2.5, 5.0] {
        for i in 0..4 {
            m.tube(leg(legs[i], z), leg(legs[(i + 1) % 4], z), 0.07, 4, false);
        }
    }
    let ring = |r: f64, z: f64| -> Vec<DVec3> {
        (0..16)
            .map(|i| {
                let t = i as f64 / 16.0 * TAU;
                f.at(u + r * t.cos(), v + r * t.sin(), z)
            })
            .collect()
    };
    let bottom = ring(3.0, 7.2);
    m.cap(&bottom);
    m.rings(&[bottom, ring(3.0, 11.4), ring(3.2, 11.4), ring(0.3, 12.9)]);
    m.tube(
        f.at(u, v - 2.9, 10.0),
        f.at(u, v - 4.9, 8.6),
        0.18,
        6,
        false,
    );
    out.push(m.finish());
}

/// A shop from `u0` to `u1` along the street, facing it: one or
/// two storeys under a gable roof hidden behind a taller false front, a
/// boardwalk with a porch roof on posts, and on two storeys a railed
/// balcony on that roof; a lantern hangs from the porch roof by the door.
fn shop(
    f: &impl Space,
    rng: &mut fastrand::Rng,
    (u0, u1): (f64, f64),
    out: &mut Vec<MeshData>,
    lamps: &mut Vec<DVec3>,
) {
    const FRONT: f64 = 0.0;
    let mut m = Mesh::new(TOWN_SHADE);
    let two = rng.bool();
    let wall = if two { 7.6 } else { 4.4 };
    let depth = range(rng, (11.0, 17.0));
    let (w, c) = (u1 - u0, (u0 + u1) / 2.0);
    f.slab(&mut m, (u0, u1), (FRONT, FRONT + depth), (0.0, wall));
    // Gable roof, ridge running back from the street.
    let ridge = wall + w * 0.28;
    let (back, e0, e1) = (FRONT + depth + 0.3, u0 - 0.3, u1 + 0.3);
    let eave = wall - 0.1;
    m.quad([
        f.at(e0, FRONT, eave),
        f.at(c, FRONT, ridge),
        f.at(c, back, ridge),
        f.at(e0, back, eave),
    ]);
    m.quad([
        f.at(c, FRONT, ridge),
        f.at(e1, FRONT, eave),
        f.at(e1, back, eave),
        f.at(c, back, ridge),
    ]);
    m.tri(
        f.at(u0, FRONT + depth, wall),
        f.at(c, FRONT + depth, ridge),
        f.at(u1, FRONT + depth, wall),
    );
    // The false front, standing above the ridge.
    let top = ridge + range(rng, (0.6, 1.6));
    let shoulder = top - 1.4;
    let poly: Vec<(f64, f64)> = match rng.usize(0..4) {
        // Flat.
        0 => vec![(u0, 0.0), (u1, 0.0), (u1, top), (u0, top)],
        // Stepped.
        1 => {
            let s = w * 0.25;
            vec![
                (u0, 0.0),
                (u1, 0.0),
                (u1, shoulder),
                (c + s, shoulder),
                (c + s, top),
                (c - s, top),
                (c - s, shoulder),
                (u0, shoulder),
            ]
        }
        // Peaked.
        2 => vec![
            (u0, 0.0),
            (u1, 0.0),
            (u1, top - 1.6),
            (c + 0.8, top),
            (c - 0.8, top),
            (u0, top - 1.6),
        ],
        // Arched.
        _ => {
            let s = w * 0.35;
            let mut p = vec![(u0, 0.0), (u1, 0.0), (u1, shoulder)];
            p.extend((0..=8).map(|i| {
                let a = PI * i as f64 / 8.0;
                (c + s * a.cos(), shoulder + 1.4 * a.sin())
            }));
            p.push((u0, shoulder));
            p
        }
    };
    let face = FRONT - 0.3;
    f.extrude(&mut m, &poly, (c, shoulder * 0.5), (face, FRONT));
    // Boardwalk, porch roof and posts.
    let edge = FRONT - 3.3;
    f.slab(&mut m, (u0, u1), (edge + 0.1, face), (0.0, 0.45));
    f.slab(&mut m, (u0, u1), (edge, face), (3.3, 3.45));
    let mut posts = vec![u0 + 0.25, u1 - 0.25];
    if w > 9.0 {
        posts.push(c);
    }
    for &u in &posts {
        let up = if two { 4.45 } else { 3.3 };
        m.tube(
            f.at(u, edge + 0.2, 0.45),
            f.at(u, edge + 0.2, up),
            0.09,
            6,
            false,
        );
    }
    if two {
        let rail = (edge + 0.15, edge + 0.25);
        f.slab(&mut m, (u0, u1), rail, (4.35, 4.45));
        let n = (w / 0.45).floor() as usize;
        for i in 1..n {
            let u = u0 + i as f64 * w / n as f64;
            f.slab(&mut m, (u - 0.03, u + 0.03), rail, (3.45, 4.35));
        }
        for u in [u0, u1 - 0.1] {
            f.slab(&mut m, (u, u + 0.1), (edge + 0.15, face), (4.35, 4.45));
        }
    }
    // Windows on the front: beside the door below, a row above.
    let glass = face - 0.03;
    for k in [-1.0, 1.0] {
        let u = c + k * w * 0.28;
        f.window(&mut m, (u - 0.5, u + 0.5), glass, (0.9, 2.3));
    }
    if two {
        for k in [-1.0, 0.0, 1.0] {
            let u = c + k * w * 0.3;
            f.window(&mut m, (u - 0.45, u + 0.45), glass, (4.6, 6.0));
        }
    }
    let side = if rng.bool() { 1.0 } else { -1.0 };
    let p = f.at(c + side * 1.2, edge + 1.2, 2.75);
    lantern_case(&mut m, p, f.at(c + side * 1.2, edge + 1.2, 3.3));
    lamps.push(p);
    out.push(m.finish());
}

/// A wind pump: a tapering lattice tower, a bladed wheel facing the
/// track and a tail vane behind it.
fn wind_pump(f: &Frame<'_>, u: f64, v: f64, out: &mut Vec<MeshData>) {
    let mut m = Mesh::new(TOWN_SHADE);
    const TOP: f64 = 9.0;
    let legs = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    let leg = |(a, b): (f64, f64), z: f64| {
        let k = 1.6 - 1.3 * z / TOP;
        f.at(u + a * k, v + b * k, z)
    };
    for &l in &legs {
        m.tube(leg(l, 0.0), leg(l, TOP), 0.07, 4, false);
    }
    for z in [3.0, 6.0] {
        for i in 0..4 {
            m.tube(leg(legs[i], z), leg(legs[(i + 1) % 4], z), 0.04, 4, false);
        }
    }
    let hub = (u, v - 0.5, TOP + 0.6);
    m.tube(
        f.at(hub.0, hub.1 - 0.2, hub.2),
        f.at(hub.0, hub.1 + 0.6, hub.2),
        0.22,
        6,
        false,
    );
    const BLADES: usize = 14;
    for i in 0..BLADES {
        let a = i as f64 / BLADES as f64 * TAU;
        let (a0, a1) = (a - 0.09, a + 0.09);
        let p = |r: f64, a: f64| f.at(hub.0 + r * a.cos(), hub.1, hub.2 + r * a.sin());
        m.quad([p(0.5, a0), p(1.9, a0), p(1.9, a1), p(0.5, a1)]);
    }
    // Tail: a rod back from the hub and a vane at its end.
    m.tube(
        f.at(hub.0, hub.1 + 0.6, hub.2),
        f.at(hub.0, hub.1 + 3.0, hub.2),
        0.05,
        4,
        false,
    );
    m.quad([
        f.at(hub.0, hub.1 + 2.2, hub.2 - 0.5),
        f.at(hub.0, hub.1 + 3.4, hub.2 - 0.3),
        f.at(hub.0, hub.1 + 3.4, hub.2 + 0.6),
        f.at(hub.0, hub.1 + 2.2, hub.2 + 0.5),
    ]);
    out.push(m.finish());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level() -> Level {
        Level::builtin("TrainTracks").unwrap().unwrap()
    }

    #[test]
    fn only_the_railway_is_in_the_west() {
        assert!(runs_on(&level()));
        let city = Level::builtin("City").unwrap().unwrap();
        assert!(!runs_on(&city));
    }

    #[test]
    fn scenery_keeps_clear_of_the_track_and_the_clouds() {
        let level = level();
        for seed in [2] {
            let models = level.model(seed).unwrap();
            let road = models.main_road();
            let (coarse, fine) = (Line::new(road), Line::with_step(road, 0.5));
            let pieces = scenery(road, seed).meshes;
            assert!(pieces.len() > 300, "{} pieces", pieces.len());
            for (k, v) in pieces
                .iter()
                .enumerate()
                .flat_map(|(k, piece)| piece.vertices.iter().map(move |v| (k, v)))
            {
                let p = DVec2::new(f64::from(v.pos[0]), f64::from(v.pos[1]));
                let z = f64::from(v.pos[2]);
                // The coarse distance is at most half its step too long.
                // Above a train (the water tower's spout) may reach over.
                if z < 6.0 && coarse.distance(p) < PLATFORM.0 + Line::STEP {
                    let d = fine.distance(p);
                    assert!(
                        d > PLATFORM.0 - 0.1,
                        "{p} {z} {d} m from the line, piece {k} of {}, {} vertices",
                        pieces.len(),
                        pieces[k].vertices.len()
                    );
                }
                assert!(
                    z < CLOUD_FLOOR || p.length() > CLOUD_REACH,
                    "{p} {z} in the clouds"
                );
                // Tilted legs dip a few centimetres at their feet.
                assert!(z > -0.1, "{p} {z} under ground");
            }
        }
    }

    #[test]
    fn one_small_town_a_lap() {
        let level = level();
        let models = level.model(4).unwrap();
        let road = models.main_road();
        let mut rng = fastrand::Rng::with_seed(9);
        let towns = towns(road, &mut rng);
        assert_eq!(towns.len(), TOWNS);
        for town in &towns {
            let (mut out, mut lamps) = (Vec::new(), Vec::new());
            build_town(town, &mut rng, &mut out, &mut lamps);
            // Station, water tower, shops, wind pump: 5 to 7 buildings.
            let buildings = out.len() - 2;
            assert!(
                (SHOPS.0 + 1..=SHOPS.1 + 1).contains(&buildings),
                "{buildings}"
            );
            // Four lanterns at the station, one at each shop, all at
            // head height or a little above, in the town.
            assert_eq!(lamps.len(), 4 + buildings - 1);
            for p in &lamps {
                assert!((2.5..3.8).contains(&p.z), "lantern at {p}");
                assert!(town.covers(p.truncate()), "lantern at {p} out of town");
            }
        }
    }

    #[test]
    fn the_same_seed_builds_the_same_scenery() {
        let level = level();
        let models = level.model(6).unwrap();
        let road = models.main_road();
        let count = |seed| {
            scenery(road, seed)
                .meshes
                .iter()
                .map(|m| m.vertices.len())
                .sum::<usize>()
        };
        assert_eq!(count(6), count(6));
        assert_ne!(count(6), count(7));
    }
}
