//! The coast road's scenery: a rugged cliff along the land side, a
//! striped lighthouse on a rocky headland out at sea, and white-sailed
//! yachts sailing slowly along the coast.
//!
//! The road runs clockwise, so the sea, on its left, is the outside of
//! the loop.  The cliff, which takes the place of the level's own stepped
//! cliffs, and the headland are meshes in the level; the
//! yachts and the lighthouse's turning beam are models posed every frame,
//! like cars.  The lantern room and the windows carry the
//! train's lamp values, so they light up after sunset in the Cartoon
//! look; the beam carries [`BEAM_BLINK`] and shows only then.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use crate::camera::Pose;
use crate::cargen::CarModel;
use crate::level::{Level, Shape};
use crate::mesh::{MeshData, Scenery, Star, Vertex};
use crate::road::Road;
use crate::shapes::{Mesh, range};
use crate::train::{HEADLAMP_BLINK, WINDOW_BLINK};

/// Whether `level` is the coast road.
pub fn runs_on(level: &Level) -> bool {
    level.name == "A Cliffside Beach"
}

/// Water with yachts on it: the coast road's sea, or a river under a
/// level's road.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Water {
    /// The sea beside the coast road.
    Sea,
    /// The level's `river` road, its surface at this height.
    River {
        /// The water's height, metres.
        surface: f64,
    },
}

impl Water {
    /// The range of the yachts' lengths overall on it, metres.
    fn lengths(self) -> (f64, f64) {
        match self {
            Water::Sea => YACHT_LENGTH,
            Water::River { .. } => RIVER_YACHT_LENGTH,
        }
    }
}

/// The water on `level` that yachts sail, if any: the coast road's sea,
/// or Overpass's river, at the height of its marshland.
pub fn water(level: &Level) -> Option<Water> {
    if runs_on(level) {
        return Some(Water::Sea);
    }
    if level.name != "Overpass" {
        return None;
    }
    level.items.iter().find_map(|item| match item {
        crate::level::Item::Shape(s) if is_water(level, s) => Some(Water::River { surface: s.y }),
        _ => None,
    })
}

/// Whether `shape` is a river's surface, which the Cartoon look colours
/// as water.
pub fn is_water(level: &Level, shape: &Shape) -> bool {
    level.name == "Overpass" && shape.id.as_deref() == Some("marshland")
}

/// Whether `shape` is part of Overpass's own structure (its shoulders,
/// rails and stakes, the deck's underside, supports and columns), which
/// the Cartoon look draws in concrete rather than in the marsh's green.
pub fn is_concrete(level: &Level, shape: &Shape) -> bool {
    level.name == "Overpass"
        && matches!(
            shape.id.as_deref(),
            Some(
                "shoulder"
                    | "underneath"
                    | "rails"
                    | "railsTop"
                    | "railStakes"
                    | "supports"
                    | "columns"
            )
        )
}

/// Whether `shape` is one of the level's own cliffs, which the coast's
/// cliff replaces.
pub fn replaces(level: &Level, shape: &Shape) -> bool {
    runs_on(level)
        && shape
            .id
            .as_deref()
            .is_some_and(|id| id.starts_with("cliffs"))
}

/// The [`Vertex::blink`] value of the lighthouse's beam: unseen by day
/// and outside the Cartoon look, a soft light after sunset in it.
pub const BEAM_BLINK: f32 = 250.0 / 255.0;

/// Shades through the palette: rock as dark as the level's cliffs, the
/// tower's pale and dark bands, the lantern room's glass by day, the
/// yachts' off-white hulls, dark spars and deckhouse windows, and white
/// sails.
const ROCK_SHADE: f64 = 0.3;
const PALE_SHADE: f64 = 0.85;
const DARK_SHADE: f64 = 0.2;
const GLASS_SHADE: f64 = 0.55;
const HULL_SHADE: f64 = 0.85;
const SPAR_SHADE: f64 = 0.12;
const SAIL_SHADE: f64 = 0.95;

/// How far out to sea the lighthouse stands from the road, metres.
const LIGHTHOUSE_OFF: f64 = 170.0;
/// The headland's height, and the tower's height on it.
const HEADLAND: f64 = 8.0;
const TOWER: f64 = 28.0;
/// How wide the lamp's glow is at night, metres.
const LAMP_GLOW: f32 = 16.0;
/// The lamp's height above the sea.
const LAMP_Z: f64 = HEADLAND + TOWER + 1.6;

/// The static scenery for `road` and the lighthouse's lamp, the same
/// for the same `seed`.
pub fn scenery(road: &Road, seed: u64) -> Scenery {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0xC0A5);
    let (mut out, mut rock) = (Vec::new(), Vec::new());
    let skyline = cliff(road, &mut rng, &mut rock);
    let spot = lighthouse_spot(road, seed);
    lighthouse(spot, &mut rng, &mut out, &mut rock);
    Scenery {
        meshes: out,
        lanterns: vec![Star::lantern(spot.extend(LAMP_Z), LAMP_GLOW)],
        garlands: vec![skyline],
        rock,
    }
}

/// Where the lighthouse stands: out to sea from a place on the road
/// picked by `seed`.
fn lighthouse_spot(road: &Road, seed: u64) -> DVec2 {
    let t = fastrand::Rng::with_seed(seed ^ 0x119E).f64();
    road.point(t) + road.normal(t) * LIGHTHOUSE_OFF
}

/// A closed ring of `n` points round `c` at height `z`, the radius at
/// each angle given by `r`.
fn ring(c: DVec2, z: f64, n: usize, r: impl Fn(f64) -> f64) -> Vec<DVec3> {
    (0..n)
        .map(|i| {
            let a = i as f64 / n as f64 * TAU;
            (c + DVec2::from_angle(a) * r(a)).extend(z)
        })
        .collect()
}

/// The headland (into `rocks`), and into `out` the tower in pale and dark
/// bands, its gallery, lantern room and roof, and the keeper's house
/// beside it.
fn lighthouse(
    at: DVec2,
    rng: &mut fastrand::Rng,
    out: &mut Vec<MeshData>,
    rocks: &mut Vec<MeshData>,
) {
    // A lumpy rock, steep at the sea and rounded on top.
    let mut rock = Mesh::new(ROCK_SHADE);
    let bumps: Vec<f64> = (0..5).map(|_| rng.f64() * TAU).collect();
    let radius = |a: f64| {
        30.0 + bumps
            .iter()
            .map(|&b| 2.0 * (a * 2.0 + b).sin())
            .sum::<f64>()
    };
    let layers = [(0.0, 1.0), (0.5, 0.86), (0.85, 0.66), (1.0, 0.5)];
    let rings: Vec<Vec<DVec3>> = layers
        .iter()
        .map(|&(h, k)| ring(at, HEADLAND * h, 24, |a| radius(a) * k))
        .collect();
    rock.cap(&rings[0]);
    rock.rings(&rings);
    for _ in 0..5 {
        let a = rng.f64() * TAU;
        let c = at + DVec2::from_angle(a) * range(rng, (30.0, 40.0));
        let (r, h) = (range(rng, (3.0, 6.0)), range(rng, (1.5, 3.5)));
        let base = ring(c, 0.0, 7, |_| r);
        rock.cap(&base);
        rock.rings(&[base, ring(c, h, 7, |_| r * 0.55)]);
    }
    rocks.push(rock.finish());

    // The tower: six bands from the headland up, tapering.
    let (bottom, top) = (3.4, 2.4);
    let tower_r = |z: f64| bottom + (top - bottom) * (z - HEADLAND) / TOWER;
    let (mut pale, mut dark) = (Mesh::new(PALE_SHADE), Mesh::new(DARK_SHADE));
    for band in 0..6 {
        let (z0, z1) = (
            HEADLAND + TOWER * band as f64 / 6.0,
            HEADLAND + TOWER * (band + 1) as f64 / 6.0,
        );
        let m = if band % 2 == 0 { &mut pale } else { &mut dark };
        m.rings(&[
            ring(at, z0, 20, |_| tower_r(z0)),
            ring(at, z1, 20, |_| tower_r(z1)),
        ]);
    }
    // Gallery and its railing, lantern room, roof and finial.
    let deck = HEADLAND + TOWER;
    let gallery = ring(at, deck, 20, |_| 3.3);
    dark.cap(&gallery);
    dark.rings(&[gallery, ring(at, deck + 0.3, 20, |_| 3.3)]);
    let rail = ring(at, deck + 1.2, 16, |_| 3.15);
    for i in 0..rail.len() {
        let (p, q) = (rail[i], rail[(i + 1) % rail.len()]);
        dark.tube(p, q, 0.04, 4, false);
        dark.tube(p - DVec3::Z * 0.9, p, 0.04, 4, false);
    }
    let mut glass = Mesh::new(GLASS_SHADE);
    let (g0, g1) = (deck + 0.3, deck + 2.6);
    let panes = ring(at, g0, 10, |_| 1.9);
    for i in 0..panes.len() {
        let (p, q) = (panes[i], panes[(i + 1) % panes.len()]);
        let up = DVec3::Z * (g1 - g0);
        glass.quad_blink([p, q, q + up, p + up], HEADLAMP_BLINK);
        dark.tube(p, p + up, 0.06, 4, false);
    }
    let roof = ring(at, g1, 10, |_| 2.3);
    dark.cap(&roof);
    dark.rings(&[roof, ring(at, g1 + 1.8, 10, |_| 0.25)]);
    let tip = at.extend(g1 + 1.8);
    dark.tube(tip, tip + DVec3::Z * 0.6, 0.12, 6, true);

    // The keeper's house on the headland, its windows lit at night.
    let side = DVec2::from_angle(rng.f64() * TAU);
    let c = at + side * 7.5;
    let (along, across) = (side.perp(), side);
    let corner = |u: f64, v: f64, z: f64| (c + along * u + across * v).extend(HEADLAND + z);
    let wall = 3.4;
    let quad = |m: &mut Mesh, u0: f64, v0: f64, u1: f64, v1: f64| {
        let base = [
            corner(u0, v0, 0.0),
            corner(u1, v0, 0.0),
            corner(u1, v1, 0.0),
            corner(u0, v1, 0.0),
        ];
        m.cap(&base);
        m.rings(&[base.to_vec(), base.map(|p| p + DVec3::Z * wall).to_vec()]);
    };
    quad(&mut dark, -4.5, -3.0, 4.5, 3.0);
    let ridge = wall + 2.0;
    dark.quad([
        corner(-4.8, -3.4, wall),
        corner(4.8, -3.4, wall),
        corner(4.8, 0.0, ridge),
        corner(-4.8, 0.0, ridge),
    ]);
    dark.quad([
        corner(-4.8, 0.0, ridge),
        corner(4.8, 0.0, ridge),
        corner(4.8, 3.4, wall),
        corner(-4.8, 3.4, wall),
    ]);
    for u in [-4.5, 4.5] {
        dark.tri(
            corner(u, -3.0, wall),
            corner(u, 0.0, ridge),
            corner(u, 3.0, wall),
        );
    }
    for v in [-3.02, 3.02] {
        for u in [-2.5, 0.0, 2.5] {
            glass.quad_blink(
                [
                    corner(u - 0.5, v, 1.0),
                    corner(u + 0.5, v, 1.0),
                    corner(u + 0.5, v, 2.3),
                    corner(u - 0.5, v, 2.3),
                ],
                WINDOW_BLINK,
            );
        }
    }
    out.extend([pale.finish(), dark.finish(), glass.finish()]);
}

// -------------------------------------------------------------- the cliff

/// Shades of the cliff's main face and of the buttresses standing out
/// from it, as the level's two rows of cliffs had.
const CLIFF_SHADE: f64 = 0.35;
const SPUR_SHADE: f64 = 0.3;
/// Metres along the road between the cliff's columns.
const CLIFF_STEP: f64 = 3.0;
/// The foot's mean distance from the road's centre line, and the nearest
/// any rock may come.
const CLIFF_FOOT: f64 = 18.0;
const CLIFF_NEAR: f64 = 12.5;
/// The farthest any of it reaches from the centre line: inside the
/// tightest bends the land side has, so it never folds over itself.
const CLIFF_FAR: f64 = 35.0;
/// The range of its height, metres.
const CLIFF_HEIGHT: (f64, f64) = (14.0, 38.0);
/// Rows up the face.
const CLIFF_ROWS: usize = 6;

/// A smooth wave round the loop, roughly -1..1: a sum of sines, each a
/// whole number of cycles round it, so that it joins up where the loop
/// closes.
struct Wave(Vec<(f64, f64, f64)>);

impl Wave {
    /// `n` sines of between `cycles.0` and `cycles.1` cycles round the loop.
    fn new(rng: &mut fastrand::Rng, n: usize, cycles: (u32, u32)) -> Wave {
        let amp = 1.0 / (n as f64).sqrt();
        Wave(
            (0..n)
                .map(|_| {
                    let k = f64::from(rng.u32(cycles.0..=cycles.1));
                    (k, rng.f64() * TAU, amp * range(rng, (0.6, 1.4)))
                })
                .collect(),
        )
    }

    /// The wave at `u`, a fraction of the way round the loop.
    fn at(&self, u: f64) -> f64 {
        self.0
            .iter()
            .map(|&(k, phase, amp)| amp * (TAU * k * u + phase).sin())
            .sum()
    }
}

/// The cliff along the land side (right) of the road: one continuous wall
/// with a ragged skyline that rises and dips, a face leaning back with
/// bulges and narrow gullies, and buttresses jutting out from it.
/// Returns its skyline, along the top of the face, for holiday lights.
fn cliff(road: &Road, rng: &mut fastrand::Rng, out: &mut Vec<MeshData>) -> Vec<DVec3> {
    let length = road.length();
    let swell = Wave::new(rng, 4, (2, 7));
    let crags = Wave::new(rng, 6, (25, 70));
    let jags = Wave::new(rng, 8, (160, 420));
    let foot = Wave::new(rng, 5, (12, 45));
    let gullies = Wave::new(rng, 4, (60, 140));
    let bulges: Vec<Wave> = (0..=CLIFF_ROWS)
        .map(|_| Wave::new(rng, 5, (40, 180)))
        .collect();
    let lean = range(rng, (0.12, 0.2));
    let mid = (CLIFF_HEIGHT.0 + CLIFF_HEIGHT.1) / 2.0;
    let half = (CLIFF_HEIGHT.1 - CLIFF_HEIGHT.0) / 2.0;
    let height = |u: f64| {
        let gully = (gullies.at(u) - 0.6).max(0.0);
        (mid + half * (0.7 * swell.at(u) + 0.35 * crags.at(u)) + 1.6 * jags.at(u) - 18.0 * gully)
            .clamp(CLIFF_HEIGHT.0 - 2.0, CLIFF_HEIGHT.1)
    };
    // The face's distance from the centre line at `u`, `s` of the way up.
    let face = |u: f64, s: f64, h: f64| {
        let gully = (gullies.at(u) - 0.6).max(0.0) * 14.0;
        let row = (s * CLIFF_ROWS as f64).round() as usize;
        let bulge = if row > 0 {
            1.4 * bulges[row].at(u)
        } else {
            0.0
        };
        (CLIFF_FOOT + 2.5 * foot.at(u) + gully + lean * h * s + bulge)
            .clamp(CLIFF_NEAR + 1.0, CLIFF_FAR - 6.0)
    };

    let mut m = Mesh::new(CLIFF_SHADE);
    let columns = (length / CLIFF_STEP).round() as usize;
    let profile = |i: usize| -> Vec<DVec3> {
        let u = (i % columns) as f64 / columns as f64;
        let (p, inward) = (road.point(u), -road.normal(u));
        let h = height(u);
        let at = |off: f64, z: f64| (p + inward * off).extend(z);
        let mut v: Vec<DVec3> = (0..=CLIFF_ROWS)
            .map(|j| {
                let s = j as f64 / CLIFF_ROWS as f64;
                at(face(u, s, h), h * s)
            })
            .collect();
        // Over the top and down the back, out of sight.
        let back = (face(u, 1.0, h) + 6.0).min(CLIFF_FAR);
        v.push(at(back, h * 0.97));
        v.push(at(back, 0.0));
        v
    };
    // A little out from the top edge and above it, so that the rock does
    // not hide half of each bulb.
    let edge = |v: &[DVec3]| {
        let out = (v[CLIFF_ROWS] - v[CLIFF_ROWS + 1])
            .truncate()
            .normalize_or_zero();
        v[CLIFF_ROWS] + out.extend(0.0) * 0.4 + DVec3::Z * 0.25
    };
    let mut last = profile(0);
    let mut skyline = vec![edge(&last)];
    for i in 1..=columns {
        let next = profile(i);
        skyline.push(edge(&next));
        for j in 0..last.len() - 1 {
            m.quad([last[j], next[j], next[j + 1], last[j + 1]]);
        }
        last = next;
    }
    out.push(m.finish());

    // Buttresses: tapering spurs standing out from the face.
    let mut spurs = Mesh::new(SPUR_SHADE);
    let mut s = range(rng, (0.0, 60.0));
    while s < length {
        let width = range(rng, (10.0, 26.0));
        let centre = s + width / 2.0;
        let u0 = centre / length;
        let h = height(u0) * range(rng, (0.35, 0.75));
        let foot_off = face(u0, 0.0, 0.0);
        let stand = range(rng, (3.0, 6.5)).min(foot_off - CLIFF_NEAR);
        // The footprint `k` of its full size at height `z`: a rounded
        // front towards the road and a back buried in the face.
        let ring = |k: f64, z: f64| -> Vec<DVec3> {
            let place = |along: f64, off: f64| {
                let u = ((centre + along) / length).rem_euclid(1.0);
                (road.point(u) - road.normal(u) * off).extend(z)
            };
            let mut v: Vec<DVec3> = (0..=8)
                .map(|a| {
                    let a = a as f64 / 8.0 * PI;
                    place(
                        -a.cos() * width / 2.0 * k,
                        foot_off - a.sin() * stand * k + (1.0 - k) * 2.0,
                    )
                })
                .collect();
            v.push(place(width / 2.0 * k, foot_off + 5.0));
            v.push(place(-width / 2.0 * k, foot_off + 5.0));
            v
        };
        spurs.rings(&[ring(1.0, 0.0), ring(0.8, h * 0.55), ring(0.4, h)]);
        s += width + range(rng, (30.0, 110.0));
    }
    out.push(spurs.finish());
    skyline
}

// ---------------------------------------------------------------- the sea

/// The models [`Sea`] poses on `water`, in this order: one yacht for
/// each boat, all of different sizes and proportions picked by `seed`,
/// and the lighthouse's beam.  Each yacht comes twice: with its sails out
/// to starboard, and mirrored, out to port, for when the wind blows them
/// that way.
pub fn build_models(seed: u64, water: Water) -> Vec<CarModel> {
    let yachts: Vec<MeshData> = designs(seed, water.lengths()).iter().map(yacht).collect();
    let mirrored: Vec<MeshData> = yachts.iter().map(mirror).collect();
    let mut models: Vec<CarModel> = yachts
        .into_iter()
        .chain(mirrored)
        .map(|opaque| CarModel {
            opaque,
            windows: MeshData::default(),
        })
        .collect();
    models.push(CarModel {
        opaque: MeshData::default(),
        windows: beam(),
    });
    models
}

/// `m` mirrored across its centre line (x to -x).
fn mirror(m: &MeshData) -> MeshData {
    let mut out = m.clone();
    for v in &mut out.vertices {
        v.pos[0] = -v.pos[0];
    }
    out
}

/// Indices into [`build_models`]: the yachts with their sails to
/// starboard, the same to port from `YACHTS`, then the beam.
const YACHTS: usize = BOATS;
const BEAM: usize = 2 * YACHTS;

/// The range of the yachts' lengths overall at sea and on a river,
/// metres.
const YACHT_LENGTH: (f64, f64) = (10.0, 32.0);
const RIVER_YACHT_LENGTH: (f64, f64) = (7.0, 16.0);
/// How far the boom swings out to leeward (+x), radians.
const BOOM_OUT: f64 = 0.3;

/// One yacht's size and proportions; the fractions are of its length.
#[derive(Debug, Clone, Copy)]
struct Design {
    /// Length overall, metres.
    length: f64,
    /// Beam, and the deck's height above the water.
    beam: f64,
    deck: f64,
    /// The waterline's start from the stern and its span: short for a
    /// classic yacht with overhangs, nearly the whole length for a modern
    /// one with a straight bow.
    waterline: (f64, f64),
    /// The deckhouse's start from the stern, its span and its height, if
    /// it has one.
    house: Option<(f64, f64, f64)>,
    /// The mast's place forward of midships, and its height above the deck.
    mast_y: f64,
    mast_h: f64,
    /// The boom's length, and the mainsail's roach.
    boom: f64,
    roach: f64,
    /// How far up the mast the jib's head goes (1 at the masthead), and how
    /// far aft of the mast its clew reaches.
    jib_head: f64,
    jib_clew: f64,
    /// The bowsprit's length, 0 for none.
    bowsprit: f64,
    /// The hull's off-white shade.
    hull_shade: f64,
}

impl Design {
    /// A random design `length` metres long, of `lengths` for its water.
    fn random(rng: &mut fastrand::Rng, length: f64, lengths: (f64, f64)) -> Design {
        let modern = rng.f64() < 0.65;
        let small = ((lengths.1 - length) / (lengths.1 - lengths.0)).clamp(0.0, 1.0);
        Design {
            length,
            // Small yachts are beamier and higher-sided for their length.
            beam: 0.2 + 0.08 * small + range(rng, (-0.015, 0.015)),
            deck: 0.045 + 0.025 * small + range(rng, (-0.005, 0.005)),
            waterline: if modern {
                (range(rng, (0.02, 0.06)), range(rng, (0.92, 0.96)))
            } else {
                (range(rng, (0.1, 0.16)), range(rng, (0.7, 0.78)))
            },
            house: (rng.f64() < 0.85).then(|| {
                (
                    range(rng, (0.22, 0.38)),
                    range(rng, (0.18, 0.38)),
                    range(rng, (0.018, 0.04)),
                )
            }),
            mast_y: range(rng, (0.0, 0.14)),
            mast_h: range(rng, (1.05, 1.6)),
            boom: range(rng, (0.28, 0.5)),
            roach: range(rng, (0.02, 0.2)),
            jib_head: if rng.bool() {
                range(rng, (0.94, 0.98))
            } else {
                range(rng, (0.75, 0.86))
            },
            jib_clew: range(rng, (0.0, 0.26)),
            bowsprit: if modern && rng.f64() < 0.6 {
                range(rng, (0.04, 0.1))
            } else {
                0.0
            },
            hull_shade: HULL_SHADE + range(rng, (-0.05, 0.05)),
        }
    }
}

/// One design for each yacht, picked by `seed`, their lengths spread
/// evenly over `lengths` so that no two are alike.
fn designs(seed: u64, lengths: (f64, f64)) -> Vec<Design> {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0x9AC7);
    let mut out: Vec<Design> = (0..YACHTS)
        .map(|i| {
            let s = (i as f64 + range(&mut rng, (0.2, 0.8))) / YACHTS as f64;
            let length = lengths.0 + (lengths.1 - lengths.0) * s;
            Design::random(&mut rng, length, lengths)
        })
        .collect();
    rng.shuffle(&mut out);
    out
}

/// A sloop built to `d`, along +y with its waterline at z = 0 (the keel
/// below it, hidden by the sea): an off-white hull, a deckhouse with a
/// dark band of windows, perhaps a bowsprit, one thin dark mast, and a big
/// white mainsail and jib, bellied out to leeward on +x.
fn yacht(d: &Design) -> MeshData {
    let length = d.length;
    let mut hull = Mesh::new(d.hull_shade);
    let mut spars = Mesh::new(SPAR_SHADE);
    let beam = length * d.beam;
    let deck = length * d.deck;
    // The outline at height `z`: `k` of the beam, spanning `span` of the
    // length from `aft` (as a fraction of it, from the stern), a fine bow
    // and a wide transom.
    let outline = |k: f64, z: f64, aft: f64, span: f64| -> Vec<DVec3> {
        let half = hull_half;
        let mut side: Vec<DVec3> = (0..=12)
            .map(|i| {
                let s = i as f64 / 12.0;
                let y = length * (aft + span * s - 0.5);
                DVec3::new((beam / 2.0 * k * half(s)).max(0.02), y, z)
            })
            .collect();
        let back: Vec<DVec3> = side
            .iter()
            .rev()
            .map(|p| DVec3::new(-p.x, p.y, z))
            .collect();
        side.extend(back);
        side
    };
    let (wl_aft, wl_span) = d.waterline;
    let keel = outline(0.3, -length * 0.05, wl_aft + 0.05, wl_span - 0.1);
    hull.cap(&keel);
    hull.rings(&[
        keel,
        outline(0.95, 0.0, wl_aft, wl_span),
        outline(1.0, deck, 0.0, 1.0),
    ]);
    // The deckhouse, its walls dark where the windows run.
    let mut windows = Mesh::new(SPAR_SHADE);
    if let Some((aft, span, height)) = d.house {
        let house = |k: f64, z: f64| outline(k, deck + length * height * z, aft, span);
        hull.rings(&[house(0.62, 0.0), house(0.6, 0.3)]);
        windows.rings(&[house(0.6, 0.3), house(0.58, 0.75)]);
        hull.rings(&[house(0.58, 0.75), house(0.52, 1.0)]);
    }

    let mut sails = Mesh::new(SAIL_SHADE);
    let r = Spars::of(d);
    mainsail(
        &mut spars,
        &mut sails,
        r.mast_y,
        deck,
        r.mast_h,
        length * d.boom,
        d.roach,
    );
    // The bowsprit, and the jib from the stem or the bowsprit's tip up the
    // mast, its clew aft of the mast; the forestay and the backstay.
    if d.bowsprit > 0.0 {
        spars.tube(r.stem, r.tack, 0.06, 4, false);
    }
    let jib_clew = DVec3::new(length * 0.09, r.mast_y - length * d.jib_clew, deck + 0.7);
    sail(
        &mut sails,
        r.tack + DVec3::Z * 0.2,
        r.jib_head,
        jib_clew,
        0.0,
        0.09,
    );
    spars.tube(r.tack, r.jib_head, 0.02, 3, false);
    spars.tube(r.masthead, r.stern, 0.02, 3, false);
    let mut data = hull.finish();
    for m in [windows, spars, sails] {
        data.append(m.finish());
    }
    data
}

/// A yacht's half-width at `s` of its length from the stern, as a
/// fraction of its half-beam: a fine bow and a wide transom.
fn hull_half(s: f64) -> f64 {
    if s > 0.45 {
        (1.0 - ((s - 0.45) / 0.55).powi(2)).max(0.0).sqrt()
    } else {
        1.0 - 0.15 * ((0.45 - s) / 0.45).powi(2)
    }
}

/// Where a yacht's rigging meets its hull and mast, in its own frame.
#[derive(Debug, Clone, Copy)]
struct Spars {
    /// The mast's place along the yacht, and its top's height.
    mast_y: f64,
    mast_h: f64,
    /// The top of the stem, and the jib's tack: the bowsprit's tip, or the
    /// stem.
    stem: DVec3,
    tack: DVec3,
    /// Where the forestay meets the mast, the masthead, and the backstay's
    /// foot on the stern.
    jib_head: DVec3,
    masthead: DVec3,
    stern: DVec3,
}

impl Spars {
    fn of(d: &Design) -> Spars {
        let length = d.length;
        let deck = length * d.deck;
        let mast_y = length * d.mast_y;
        let mast_h = deck + length * d.mast_h;
        let stem = DVec3::new(0.0, length * 0.5 - 0.1, deck);
        Spars {
            mast_y,
            mast_h,
            stem,
            tack: stem + DVec3::new(0.0, length * d.bowsprit, 0.05),
            jib_head: DVec3::new(0.0, mast_y + 0.15, mast_h * d.jib_head),
            masthead: DVec3::new(0.0, mast_y, mast_h),
            stern: DVec3::new(0.0, -length * 0.5 + 0.3, deck + 0.3),
        }
    }
}

/// A yacht's lights in its own frame: the navigation lamps (colour 0
/// white, 1 red, 2 green) and the holiday bulbs dressing it overall
/// (colour 0..3, see [`Star::bulb`]).
#[derive(Debug, Clone, Default)]
struct Rigging {
    lamps: Vec<(DVec3, u32)>,
    bulbs: Vec<(DVec3, u32)>,
}

/// How wide a navigation lamp's glow is, metres.
const NAV_LAMP: f32 = 1.2;
/// The holiday bulbs' spacing along the mast and the stays, and round
/// the deck edge, and their size, metres.
const BOAT_BULB_SPACING: f64 = 1.1;
const DECK_BULB_SPACING: f64 = 0.8;
const BOAT_BULB: f32 = 0.9;

impl Rigging {
    /// The lights of a yacht built to `d`: red to port (-x) and green to
    /// starboard at the bow, white at the stern and the masthead; and
    /// bulbs in red, green and yellow in turn up the forestay, the mast
    /// and the backstay, and round the deck edge.
    fn of(d: &Design) -> Rigging {
        let r = Spars::of(d);
        let deck = d.length * d.deck;
        let bow_y = d.length * 0.35;
        let bow_x = d.length * d.beam * 0.5 * 0.6;
        let lamps = vec![
            (DVec3::new(-bow_x, bow_y, deck + 0.3), 1),
            (DVec3::new(bow_x, bow_y, deck + 0.3), 2),
            (r.stern + DVec3::Z * 0.2, 0),
            (r.masthead + DVec3::Z * 0.3, 0),
        ];
        let mut bulbs = Vec::new();
        let mut string = |line: &[DVec3], spacing: f64| {
            for pair in line.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let n = (a.distance(b) / spacing).ceil().max(1.0) as usize;
                for k in 0..n {
                    let colour = [1, 2, 3][bulbs.len() % 3];
                    bulbs.push((a.lerp(b, k as f64 / n as f64), colour));
                }
            }
        };
        string(
            &[r.tack, r.jib_head, r.masthead, r.stern],
            BOAT_BULB_SPACING,
        );
        string(
            &[DVec3::new(0.0, r.mast_y, deck + 0.5), r.masthead],
            BOAT_BULB_SPACING,
        );
        // Round the deck edge, a little above it, from the stern to the
        // bow and back.
        let edge: Vec<DVec3> = (0..=24)
            .map(|i| {
                let s = if i <= 12 { i } else { 24 - i } as f64 / 12.0;
                let side = if i <= 12 { 1.0 } else { -1.0 };
                let x = side * d.length * d.beam / 2.0 * hull_half(s) * 0.97;
                DVec3::new(x, d.length * (s - 0.5), deck + 0.15)
            })
            .collect();
        string(&edge, DECK_BULB_SPACING);
        Rigging { lamps, bulbs }
    }
}

/// A mast at `y` from the deck to `top`, a boom of `boom` metres swung
/// out to leeward, and the mainsail between them, its leech curving out
/// by `roach`.
fn mainsail(
    spars: &mut Mesh,
    sails: &mut Mesh,
    y: f64,
    deck: f64,
    top: f64,
    boom: f64,
    roach: f64,
) {
    let foot = DVec3::new(0.0, y, deck);
    let head = DVec3::new(0.0, y, top);
    spars.tube(foot, head, 0.09, 4, false);
    let tack = DVec3::new(0.0, y, deck + 1.2);
    let clew = tack + DVec3::new(BOOM_OUT.sin(), -BOOM_OUT.cos(), 0.0) * boom;
    spars.tube(tack, clew, 0.07, 4, false);
    sail(
        sails,
        tack + DVec3::Z * 0.1,
        head - DVec3::Z * 0.2,
        clew + DVec3::Z * 0.1,
        roach,
        0.1,
    );
}

/// A sail from its `tack` up the luff to its `head` and back down the
/// leech to its `clew`: the leech curving out by `roach` of the foot's
/// length at mid-height, and the cloth bellied out to leeward (+x) by
/// `camber` of its chord, so it shows its shape from every side.
fn sail(m: &mut Mesh, tack: DVec3, head: DVec3, clew: DVec3, roach: f64, camber: f64) {
    const ROWS: usize = 8;
    const COLUMNS: usize = 4;
    let foot = clew - tack;
    let out = DVec3::new(foot.x, foot.y, 0.0).normalize_or(DVec3::NEG_Y);
    let mut belly = (head - tack).cross(foot).normalize_or(DVec3::X);
    if belly.x < 0.0 {
        belly = -belly;
    }
    let at = |i: usize, j: usize| {
        let v = i as f64 / ROWS as f64;
        let u = j as f64 / COLUMNS as f64;
        let luff = tack.lerp(head, v);
        let leech = clew.lerp(head, v) + out * roach * foot.length() * (PI * v).sin();
        let chord = luff.distance(leech);
        luff.lerp(leech, u) + belly * camber * chord * 4.0 * u * (1.0 - u)
    };
    for i in 0..ROWS {
        for j in 0..COLUMNS {
            m.quad([at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)]);
        }
    }
}

/// How far the beam reaches, metres, and its half-width there and at the
/// lamp.
const BEAM_LENGTH: f64 = 900.0;
const BEAM_FAR: f64 = 38.0;
const BEAM_NEAR: f64 = 0.7;
/// The beam's opacity at the lamp (none at its far end).
const BEAM_ALPHA: f32 = 0.3;

/// The lighthouse's beam: two shafts from the lamp, front and back along
/// y, square in section, widening and fading away from it.
fn beam() -> MeshData {
    let mut data = MeshData::default();
    let vertex = |p: DVec3, alpha: f32| Vertex {
        pos: [p.x as f32, p.y as f32, p.z as f32],
        shade: 1.0,
        alpha,
        fade: 0.0,
        bulge: 0.0,
        blink: BEAM_BLINK,
        id: 0,
    };
    for dir in [1.0, -1.0] {
        let corner = |r: f64, k: usize| {
            let w = BEAM_NEAR + (BEAM_FAR - BEAM_NEAR) * r / BEAM_LENGTH;
            let (x, z) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][k];
            DVec3::new(x * w, dir * (r + 1.0), LAMP_Z + z * w * 0.45)
        };
        for k in 0..4 {
            let j = (k + 1) % 4;
            let (a, b) = (
                vertex(corner(0.0, k), BEAM_ALPHA),
                vertex(corner(0.0, j), BEAM_ALPHA),
            );
            let (c, d) = (
                vertex(corner(BEAM_LENGTH, j), 0.0),
                vertex(corner(BEAM_LENGTH, k), 0.0),
            );
            data.vertices.extend([a, b, c, a, c, d]);
        }
    }
    data
}

/// How many yachts sail along the coast, how far beyond the road's
/// widest reach their courses run (well out, for a calm, distant view),
/// and their speeds, metres a second (a slow drift).
const BOATS: usize = 8;
const BOAT_OFF: (f64, f64) = (150.0, 650.0);
const BOAT_SPEED: (f64, f64) = (0.8, 1.6);
/// How far courses keep apart, so that yachts never meet.
const BOAT_GAP: f64 = 12.0;
/// How far the yachts keep from the lighthouse, clear of its headland,
/// and over how long a stretch of their course they swing out round it.
const HEADLAND_CLEAR: f64 = 70.0;
const DETOUR: f64 = 250.0;
/// How long the beam takes to turn once, seconds.
const BEAM_TURN: f64 = 14.0;

/// How many of the coast's boats go up and down a stretch along the
/// shore, coming about at each end: how far out, how long a stretch, how
/// far either side of it, how fast (metres a second), so that one comes
/// about every minute or two.
const TACKERS: usize = 2;
const TACK_OFF: (f64, f64) = (180.0, 320.0);
const TACK_SPAN: (f64, f64) = (100.0, 200.0);
const TACK_SIDE: (f64, f64) = (12.0, 25.0);
const TACK_SPEED: (f64, f64) = (1.6, 2.4);

/// How far a river's boats keep from the level's road (its centre line),
/// so that no mast passes under a bridge.
const BRIDGE_CLEAR: f64 = 45.0;
/// A river boat's course: up one side of a stretch of river and down the
/// other, this far either side of the river's centre line, round the
/// ends; and the stretch's length.
const RIVER_SIDE: (f64, f64) = (10.0, 28.0);
const RIVER_SPAN: (f64, f64) = (120.0, 420.0);
/// How far apart river boats' stretches keep, metres.
const RIVER_GAP: f64 = 30.0;
/// How many boats a river carries, at most.
const RIVER_BOATS: usize = 6;

/// Where a boat sails.
#[derive(Debug, Clone)]
enum Course {
    /// A circle of `radius` round the coast loop's centre, from angle
    /// `start`, `dir` +1 anticlockwise.
    Circle { radius: f64, start: f64, dir: f64 },
    /// Round a stretch of river `span` metres long from `from` metres
    /// along it, `side` metres either side of its centre line; `start`
    /// metres round, `dir` +1 up the river's right side first.
    River {
        from: f64,
        span: f64,
        side: f64,
        start: f64,
        dir: f64,
    },
    /// Up and down a straight stretch out at sea `span` metres long from
    /// `origin` along `along`, `side` metres either side of it, turning at
    /// each end (so the boat comes about and its sails swing across);
    /// `start` metres round, `dir` +1 along its right side first.
    Tack {
        origin: DVec2,
        along: DVec2,
        span: f64,
        side: f64,
        start: f64,
        dir: f64,
    },
}

/// Where a boat `q` metres round a stretch `span` long and `side` either
/// side of it is: metres along the stretch and across it (+ to the
/// left).  Up the right side, round the far end, back down the left side,
/// round the near end.
fn round_stretch(q: f64, span: f64, side: f64) -> (f64, f64) {
    let turn = PI * side;
    let q = q.rem_euclid(2.0 * (span + turn));
    if q < span {
        (q, -side)
    } else if q < span + turn {
        let a = (q - span) / side;
        (span + side * a.sin(), -side * a.cos())
    } else if q < 2.0 * span + turn {
        (span - (q - span - turn), side)
    } else {
        let a = (q - 2.0 * span - turn) / side;
        (-side * a.sin(), side * a.cos())
    }
}

/// A yacht on its course, heeled by the wind, rocking a little.
#[derive(Debug, Clone)]
struct Boat {
    model: usize,
    course: Course,
    speed: f64,
    heel: f64,
    /// Roll and pitch on top of the heel: (amplitude in radians, period in
    /// seconds, phase).
    roll: (f64, f64, f64),
    pitch: (f64, f64, f64),
}

impl Boat {
    /// A boat with `model` on `course`, its speed and motion from `rng`.
    fn new(rng: &mut fastrand::Rng, model: usize, course: Course) -> Boat {
        Boat {
            model,
            course,
            speed: range(rng, BOAT_SPEED),
            heel: range(rng, (8.0, 13.0)).to_radians(),
            roll: (
                range(rng, (1.0, 2.5)).to_radians(),
                range(rng, (5.0, 8.0)),
                rng.f64() * TAU,
            ),
            pitch: (
                range(rng, (0.8, 1.6)).to_radians(),
                range(rng, (4.0, 6.0)),
                rng.f64() * TAU,
            ),
        }
    }
}

/// What moves on the water: the yachts, and on the coast the
/// lighthouse's beam.
#[derive(Debug, Clone)]
pub struct Sea {
    boats: Vec<Boat>,
    /// The coast loop's centre, round which the coast's boats sail.
    centre: DVec2,
    /// The lighthouse's lamp, on the coast.
    lamp: Option<DVec2>,
    /// The river the boats sail, and the water's height.
    river: Option<Road>,
    surface: f64,
    /// The way the wind blows, the same for every boat.
    wind: DVec2,
    beam_phase: f64,
    time: f64,
    /// Each yacht model's lights, in its own frame.
    rigging: Vec<Rigging>,
    /// The boats' lights where they are now.
    lamps: Vec<Star>,
    /// Where the viewer is and which way they look (unit), if known.
    eye: Option<(DVec2, DVec2)>,
    /// Whether the weather suits the yachts, once told.
    fair: Option<bool>,
    /// Which boats bad weather keeps away.
    away: Vec<bool>,
}

impl Sea {
    /// The sea beside the coast `road`, the same for the same `seed`.
    pub fn new(road: &Road, seed: u64) -> Sea {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0x5EA5);
        let lamp = lighthouse_spot(road, seed);
        let points: Vec<DVec2> = (0..400).map(|i| road.point(f64::from(i) / 400.0)).collect();
        let centre = points.iter().copied().sum::<DVec2>() / points.len() as f64;
        let reach = points
            .iter()
            .map(|p| p.distance(centre))
            .fold(0.0, f64::max);
        let mut boats: Vec<Boat> = Vec::new();
        // The distances from the centre each boat's course spans.
        let mut bands: Vec<(f64, f64)> = Vec::new();
        let clear = |bands: &[(f64, f64)], lo: f64, hi: f64| {
            bands
                .iter()
                .all(|&(a, b)| hi + BOAT_GAP < a || b + BOAT_GAP < lo)
        };
        let mut tries = 0;
        // A few go up and down a stretch along the shore, coming about at
        // each end; the rest sail on round the coast.
        while boats.len() < TACKERS && tries < 1000 {
            tries += 1;
            let radius = reach + range(&mut rng, TACK_OFF);
            let (span, side) = (range(&mut rng, TACK_SPAN), range(&mut rng, TACK_SIDE));
            let at = DVec2::from_angle(rng.f64() * TAU);
            let along = at.perp();
            let origin = centre + at * radius - along * (span / 2.0);
            let points: Vec<DVec2> = (0..64)
                .map(|k| {
                    let (s, off) =
                        round_stretch(f64::from(k) / 64.0 * 2.0 * (span + PI * side), span, side);
                    origin + along * s + along.perp() * off
                })
                .collect();
            let far = |p: &DVec2| p.distance(centre);
            let lo = points.iter().map(far).fold(f64::MAX, f64::min);
            let hi = points.iter().map(far).fold(0.0, f64::max);
            let headland = points
                .iter()
                .all(|p| p.distance(lamp) > HEADLAND_CLEAR + 20.0);
            if !headland || !clear(&bands, lo, hi) {
                continue;
            }
            bands.push((lo, hi));
            let dir = if rng.bool() { 1.0 } else { -1.0 };
            let start = rng.f64() * 2.0 * (span + PI * side);
            let course = Course::Tack {
                origin,
                along,
                span,
                side,
                start,
                dir,
            };
            let mut boat = Boat::new(&mut rng, boats.len(), course);
            boat.speed = range(&mut rng, TACK_SPEED);
            boats.push(boat);
        }
        while boats.len() < BOATS && tries < 2000 {
            tries += 1;
            let off = BOAT_OFF.0 + (BOAT_OFF.1 - BOAT_OFF.0) * rng.f64().powf(1.3);
            let radius = reach + off;
            if !clear(&bands, radius, radius) {
                continue;
            }
            bands.push((radius, radius));
            let course = Course::Circle {
                radius,
                start: rng.f64() * TAU,
                dir: if rng.bool() { 1.0 } else { -1.0 },
            };
            boats.push(Boat::new(&mut rng, boats.len(), course));
        }
        Sea::with(
            boats,
            centre,
            Some(lamp),
            None,
            0.0,
            &mut rng,
            seed,
            Water::Sea,
        )
    }

    /// The boats on `river` at height `surface`, each round its own
    /// stretch, all well clear of the level's `road`; the same for the
    /// same `seed`.
    pub fn on_river(river: &Road, road: &Road, surface: f64, seed: u64) -> Sea {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0x21FE);
        let line = crate::shapes::Line::with_step(road, 2.0);
        let length = river.length();
        let place = |s: f64, off: f64| {
            let u = (s / length).rem_euclid(1.0);
            river.point(u) + river.normal(u) * off
        };
        let mut taken: Vec<(f64, f64)> = Vec::new();
        let mut boats: Vec<Boat> = Vec::new();
        let mut tries = 0;
        while boats.len() < RIVER_BOATS && tries < 3000 {
            tries += 1;
            let from = rng.f64() * length;
            let span = range(&mut rng, RIVER_SPAN);
            let side = range(&mut rng, RIVER_SIDE);
            let (lo, hi) = (from - side - RIVER_GAP, from + span + side + RIVER_GAP);
            let overlaps = taken.iter().any(|&(a, b)| {
                // On the loop: compare with the other stretch moved round
                // by a whole loop either way too.
                [-length, 0.0, length]
                    .iter()
                    .any(|k| lo < b + k && a + k < hi)
            });
            if overlaps {
                continue;
            }
            // Clear of the road all round, and on bends gentle enough to
            // sail round on the outside.
            let steps = ((span + 2.0 * side) / 5.0).ceil() as usize;
            let clear = (0..=steps).all(|k| {
                let s = from - side + k as f64 * 5.0;
                [-side, 0.0, side]
                    .iter()
                    .all(|&off| line.distance(place(s, off)) > BRIDGE_CLEAR)
            });
            let gentle = (0..=steps).all(|k| {
                let s = from - side + k as f64 * 5.0;
                let (a, b, c) = (place(s - 5.0, 0.0), place(s, 0.0), place(s + 5.0, 0.0));
                let turn = (b - a).perp_dot(c - b).abs() / ((b - a).length() * (c - b).length());
                // The radius is about 5 / turn; keep it past twice the side.
                turn * 2.0 * side < 5.0
            });
            if !clear || !gentle {
                continue;
            }
            taken.push((lo, hi));
            let course = Course::River {
                from,
                span,
                side,
                start: rng.f64() * (2.0 * span + TAU * side),
                dir: if rng.bool() { 1.0 } else { -1.0 },
            };
            boats.push(Boat::new(&mut rng, boats.len(), course));
        }
        Sea::with(
            boats,
            DVec2::ZERO,
            None,
            Some(river.clone()),
            surface,
            &mut rng,
            seed,
            Water::River { surface },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn with(
        boats: Vec<Boat>,
        centre: DVec2,
        lamp: Option<DVec2>,
        river: Option<Road>,
        surface: f64,
        rng: &mut fastrand::Rng,
        seed: u64,
        water: Water,
    ) -> Sea {
        let mut sea = Sea {
            away: vec![false; boats.len()],
            eye: None,
            fair: None,
            boats,
            centre,
            lamp,
            river,
            surface,
            wind: DVec2::from_angle(rng.f64() * TAU),
            beam_phase: rng.f64() * TAU,
            time: 0.0,
            rigging: designs(seed, water.lengths())
                .iter()
                .map(Rigging::of)
                .collect(),
            lamps: Vec::new(),
        };
        sea.place_lamps();
        sea
    }

    /// Tell where the viewer is and the way they look, so that yachts
    /// leave and come back only out of their sight.
    pub fn watch(&mut self, at: DVec2, heading: f64) {
        self.eye = Some((at, DVec2::from_angle(heading)));
    }

    /// Tell whether the weather suits the yachts: in bad weather each
    /// leaves once out of sight, and when it clears each comes back out of
    /// sight. The first word puts them where the weather wants them at
    /// once.
    pub fn set_fair(&mut self, fair: bool) {
        if self.fair.is_none() {
            self.away.fill(!fair);
        }
        self.fair = Some(fair);
    }

    /// Advance `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        self.time += dt;
        let keep_away = self.fair == Some(false);
        for i in 0..self.boats.len() {
            if self.away[i] != keep_away
                && crate::air::out_of_sight(self.at(&self.boats[i], self.time), self.eye)
            {
                self.away[i] = keep_away;
            }
        }
        self.place_lamps();
    }

    /// The boats' navigation lamps and holiday bulbs where they are now
    /// (the shader shows each kind only when it is lit).
    pub fn lamps(&self) -> &[Star] {
        &self.lamps
    }

    fn place_lamps(&mut self) {
        let mut lamps = std::mem::take(&mut self.lamps);
        lamps.clear();
        for (model, pose) in self.poses() {
            if model >= BEAM {
                continue;
            }
            // Both trims of a yacht carry the same lights: the sidelights
            // stay red to port and green to starboard.
            let Some(rig) = self.rigging.get(model % YACHTS) else {
                continue;
            };
            let m = crate::camera::car_model(&pose);
            lamps.extend(
                rig.lamps
                    .iter()
                    .map(|&(p, c)| Star::lamp(m.transform_point3(p), NAV_LAMP, c)),
            );
            lamps.extend(
                rig.bulbs
                    .iter()
                    .map(|&(p, c)| Star::bulb(m.transform_point3(p), BOAT_BULB, c)),
            );
        }
        self.lamps = lamps;
    }

    /// How `boat` heading `forward` sails in the wind: its model, with the
    /// sails to the side the wind blows them, and its heel that way (+ to
    /// starboard): most with the wind on its beam, less running before
    /// it, upright with the wind dead ahead or astern.
    fn trim(&self, boat: &Boat, forward: DVec2) -> (usize, f64) {
        let starboard = DVec2::new(forward.y, -forward.x);
        let across = self.wind.dot(starboard);
        let astern = self.wind.dot(forward).max(0.0);
        let heel = boat.heel * across.abs().sqrt() * (1.0 - 0.5 * astern);
        if across >= 0.0 {
            (boat.model, heel)
        } else {
            (boat.model + YACHTS, -heel)
        }
    }

    /// Where `boat` is `time` seconds in.
    fn at(&self, boat: &Boat, time: f64) -> DVec2 {
        match boat.course {
            Course::Circle { radius, start, dir } => {
                self.circle(radius, start + dir * boat.speed * time / radius)
            }
            Course::River {
                from,
                span,
                side,
                start,
                dir,
            } => {
                let Some(river) = &self.river else {
                    return DVec2::ZERO;
                };
                let (s, off) = round_stretch(start + dir * boat.speed * time, span, side);
                let u = ((from + s) / river.length()).rem_euclid(1.0);
                river.point(u) + river.normal(u) * off
            }
            Course::Tack {
                origin,
                along,
                span,
                side,
                start,
                dir,
            } => {
                let (s, off) = round_stretch(start + dir * boat.speed * time, span, side);
                origin + along * s + along.perp() * off
            }
        }
    }

    /// The point at angle `a` round the coast loop on a circle of
    /// `radius`, swung out beyond the lighthouse where the circle would
    /// pass too near it.
    fn circle(&self, radius: f64, a: f64) -> DVec2 {
        let mut r = radius;
        if let Some(lamp) = self.lamp {
            let lamp = lamp - self.centre;
            let (lamp_r, lamp_a) = (lamp.length(), lamp.to_angle());
            let apart = ((a - lamp_a + PI).rem_euclid(TAU) - PI).abs() * radius;
            let wide = lamp_r + HEADLAND_CLEAR;
            if r > lamp_r - HEADLAND_CLEAR && r < wide && apart < DETOUR {
                let t = 1.0 - apart / DETOUR;
                r += (wide - r) * t * t * (3.0 - 2.0 * t);
            }
        }
        self.centre + DVec2::from_angle(a) * r
    }

    /// Every model to draw now: an index into [`build_models`] and its
    /// pose.
    pub fn poses(&self) -> Vec<(usize, Pose)> {
        let wave =
            |(amp, period, phase): (f64, f64, f64)| amp * (TAU * self.time / period + phase).sin();
        let mut out: Vec<(usize, Pose)> = self
            .boats
            .iter()
            .zip(&self.away)
            .filter(|&(_, &away)| !away)
            .map(|(b, _)| {
                let at = self.at(b, self.time);
                let ahead = self.at(b, self.time + 1.0 / b.speed) - at;
                let (model, heel) = self.trim(b, ahead.normalize_or(DVec2::Y));
                let pose = Pose {
                    roll: heel + wave(b.roll),
                    climb: wave(b.pitch),
                    height: self.surface,
                    ..Pose::new(at, ahead.to_angle())
                };
                (model, pose)
            })
            .collect();
        if let Some(lamp) = self.lamp {
            let turn = self.beam_phase + TAU * self.time / BEAM_TURN;
            out.push((BEAM, Pose::new(lamp, turn)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::Line;

    fn level() -> Level {
        Level::builtin("CliffsideBeach").unwrap().unwrap()
    }

    #[test]
    fn only_the_coast_road_has_it() {
        assert!(runs_on(&level()));
        assert!(!runs_on(&Level::builtin("City").unwrap().unwrap()));
    }

    #[test]
    fn the_scenery_keeps_off_the_road_and_out_of_the_ground() {
        let level = level();
        for seed in [1, 2] {
            let models = level.model(seed).unwrap();
            let road = models.main_road();
            let line = Line::with_step(road, 1.0);
            let pieces = scenery(road, seed).meshes;
            assert!(!pieces.is_empty());
            for v in pieces.iter().flat_map(|m| &m.vertices) {
                let p = DVec2::new(f64::from(v.pos[0]), f64::from(v.pos[1]));
                let z = f64::from(v.pos[2]);
                assert!(z > -0.1, "{p} {z} under ground");
                if z < 3.5 {
                    let d = line.distance(p);
                    assert!(d > 7.5, "{p} {z} {d} m from the line");
                }
            }
        }
    }

    #[test]
    fn the_cliff_replaces_the_levels_own_and_stays_beside_the_road() {
        let level = level();
        let replaced = level
            .items
            .iter()
            .filter(|item| matches!(item, crate::level::Item::Shape(s) if replaces(&level, s)))
            .count();
        assert_eq!(replaced, 2, "both rows of the level's cliffs");
        for seed in [1, 7] {
            let models = level.model(seed).unwrap();
            let road = models.main_road();
            let line = Line::with_step(road, 1.0);
            let samples: Vec<DVec2> = (0..1000).map(|i| road.point(i as f64 / 1000.0)).collect();
            let mut rng = fastrand::Rng::with_seed(seed);
            let mut out = Vec::new();
            cliff(road, &mut rng, &mut out);
            let mut top: f64 = 0.0;
            for (k, v) in out.iter().flat_map(|m| &m.vertices).enumerate() {
                let p = DVec2::new(f64::from(v.pos[0]), f64::from(v.pos[1]));
                let d = line.distance(p);
                assert!(d > CLIFF_NEAR - 1.0, "seed {seed}: {p} {d} m from the line");
                assert!(d < CLIFF_FAR + 1.0, "seed {seed}: {p} {d} m from the line");
                top = top.max(f64::from(v.pos[2]));
                if k % 17 != 0 {
                    continue;
                }
                // On the land side, right of the road.
                let t = (0..samples.len())
                    .min_by(|&a, &b| p.distance(samples[a]).total_cmp(&p.distance(samples[b])))
                    .map_or(0.0, |i| i as f64 / samples.len() as f64);
                assert!(
                    (p - road.point(t)).dot(road.normal(t)) < 0.0,
                    "{p} on the sea side"
                );
            }
            assert!(top > CLIFF_HEIGHT.1 - 6.0, "seed {seed}: {top} m at most");
        }
    }

    #[test]
    fn the_lighthouse_stands_out_at_sea() {
        let level = level();
        for seed in [1, 2, 3, 7] {
            let models = level.model(seed).unwrap();
            let road = models.main_road();
            let d = Line::new(road).distance(lighthouse_spot(road, seed));
            assert!(
                d > LIGHTHOUSE_OFF - 40.0,
                "seed {seed}: {d} m from the road"
            );
        }
    }

    #[test]
    fn yachts_sail_clear_of_the_road_and_the_lighthouse() {
        let level = level();
        for seed in [2, 7] {
            let models = level.model(seed).unwrap();
            let road = models.main_road();
            let line = Line::new(road);
            let mut sea = Sea::new(road, seed);
            let start = sea.poses();
            assert_eq!(start.len(), BOATS + 1);
            // Twenty minutes, checked every 5 s.
            for _ in 0..240 {
                for _ in 0..50 {
                    sea.step(0.1);
                }
                for (m, pose) in sea.poses().iter().take(BOATS) {
                    assert!(*m < BEAM);
                    let p = pose.position;
                    assert!(line.distance(p) > BOAT_OFF.0 - 10.0, "{p} near the road");
                    assert!(
                        p.distance(sea.lamp.unwrap()) > HEADLAND_CLEAR - 5.0,
                        "{p} on the headland"
                    );
                    assert!(pose.roll.abs() < 16.0_f64.to_radians());
                }
            }
            // Those sailing round the coast move on at their speed.
            for ((_, a), (_, b)) in start.iter().zip(sea.poses()).take(BOATS).skip(TACKERS) {
                assert!(a.position.distance(b.position) > 10.0);
            }
            // The beam turns once every BEAM_TURN seconds.
            let turned = sea.poses()[BOATS].1.angle - start[BOATS].1.angle;
            assert!((turned - TAU * 1200.0 / BEAM_TURN).abs() < 1e-6);
        }
    }

    #[test]
    fn bad_weather_sends_the_yachts_away_out_of_sight() {
        let overpass = Level::builtin("Overpass").unwrap().unwrap();
        for (name, level) in [("coast", level()), ("river", overpass)] {
            let models = level.model(3).unwrap();
            let road = models.main_road();
            let mut sea = match water(&level) {
                Some(Water::River { surface }) => {
                    Sea::on_river(&models.roads["river"], road, surface, 3)
                }
                _ => Sea::new(road, 3),
            };
            sea.set_fair(true);
            let lap = road.length();
            // Driving round at 25 m/s: fair for ten minutes, bad for
            // twenty, fair for twenty, watched each second.
            for k in 0..3000 {
                let fair = !(600..1800).contains(&k);
                sea.set_fair(fair);
                let along = (f64::from(k) * 25.0 / lap).fract();
                let at = road.point(along);
                let ahead = road.point((along + 0.001).fract()) - at;
                sea.watch(at, ahead.y.atan2(ahead.x));
                let look = ahead.normalize();
                let before = sea.away.clone();
                sea.step(1.0);
                for (i, (&was, &is)) in before.iter().zip(&sea.away).enumerate() {
                    if was != is {
                        let p = sea.at(&sea.boats[i], sea.time);
                        let seen = (p - at).dot(look) > 0.0 && p.distance(at) < 2500.0;
                        assert!(!seen, "{name}: a yacht came or went in sight at {k} s");
                        assert_eq!(is, !fair, "{name}: changed against the weather");
                    }
                }
                if k == 1799 || k == 2999 {
                    let all = &sea.away;
                    assert!(all.iter().all(|&a| a == !fair), "{name} at {k} s: {all:?}");
                }
            }
            let boats = sea.poses().iter().filter(|(m, _)| *m < BEAM).count();
            assert_eq!(boats, sea.boats.len(), "{name}");
        }
    }

    #[test]
    fn some_coast_yachts_come_about_every_minute_or_two() {
        let level = level();
        for seed in [1, 2, 7] {
            let models = level.model(seed).unwrap();
            let mut sea = Sea::new(models.main_road(), seed);
            let tackers = sea
                .boats
                .iter()
                .filter(|b| matches!(b.course, Course::Tack { .. }))
                .count();
            assert_eq!(tackers, TACKERS, "seed {seed}");
            // Over ten minutes each one turns round and its sails swing
            // across at least twice.
            let mut swaps = [0; TACKERS];
            let mut last: Vec<usize> = sea.poses().iter().take(TACKERS).map(|p| p.0).collect();
            let mut headings: Vec<Vec<f64>> = vec![Vec::new(); TACKERS];
            for _ in 0..600 {
                sea.step(1.0);
                for (k, (m, pose)) in sea.poses().into_iter().take(TACKERS).enumerate() {
                    if m != last[k] {
                        swaps[k] += 1;
                        last[k] = m;
                    }
                    headings[k].push(pose.angle);
                    assert_eq!(m % YACHTS, k, "the same yacht");
                }
            }
            for (k, h) in headings.iter().enumerate() {
                let (a, b) = (h[0], h[h.len() / 2]);
                let spread = h
                    .iter()
                    .map(|x| DVec2::from_angle(*x))
                    .fold(f64::MAX, |m, v| m.min(v.dot(DVec2::from_angle(a))));
                assert!(
                    spread < -0.9,
                    "seed {seed} boat {k}: turns round ({a}, {b})"
                );
                assert!(swaps[k] >= 2, "seed {seed} boat {k}: {} swaps", swaps[k]);
            }
        }
    }

    #[test]
    fn river_yachts_sail_their_own_stretches_clear_of_the_bridges() {
        let overpass = Level::builtin("Overpass").unwrap().unwrap();
        let Some(Water::River { surface }) = water(&overpass) else {
            panic!("Overpass has a river");
        };
        assert!(surface < 0.0);
        assert_eq!(water(&Level::builtin("City").unwrap().unwrap()), None);
        assert_eq!(water(&level()), Some(Water::Sea));
        for seed in [1, 2, 7] {
            let models = overpass.model(seed).unwrap();
            let (road, river) = (models.main_road(), &models.roads["river"]);
            let line = Line::new(road);
            let banks = Line::new(river);
            let mut sea = Sea::on_river(river, road, surface, seed);
            let start = sea.poses();
            assert!(start.len() >= 3, "seed {seed}: {} boats", start.len());
            assert!(start.iter().all(|&(m, _)| m < BEAM), "no beam on a river");
            for _ in 0..240 {
                for _ in 0..50 {
                    sea.step(0.1);
                }
                for (_, pose) in sea.poses() {
                    let p = pose.position;
                    assert!(line.distance(p) > BRIDGE_CLEAR - 1.0, "{p} by a bridge");
                    assert!(banks.distance(p) < RIVER_SIDE.1 + 1.0, "{p} off the river");
                    assert_eq!(pose.height, surface);
                }
            }
            for ((_, a), (_, b)) in start.iter().zip(sea.poses()) {
                assert!(a.position.distance(b.position) > 1.0);
            }
            // River yachts are small, and carry their lights too.
            let lengths = designs(seed, RIVER_YACHT_LENGTH);
            assert!(lengths.iter().all(|d| d.length <= RIVER_YACHT_LENGTH.1));
            assert!(sea.lamps().len() > start.len() * 20);
            assert_eq!(
                build_models(seed, Water::River { surface }).len(),
                2 * YACHTS + 1
            );
        }
    }

    #[test]
    fn yachts_show_big_white_sails_on_thin_masts() {
        for d in designs(7, YACHT_LENGTH)
            .into_iter()
            .chain(designs(7, RIVER_YACHT_LENGTH))
        {
            let (length, m) = (d.length, yacht(&d));
            let sail: Vec<&Vertex> = m
                .vertices
                .iter()
                .filter(|v| v.shade == SAIL_SHADE as f32)
                .collect();
            let top = sail.iter().map(|v| v.pos[2]).fold(0.0, f32::max);
            assert!(f64::from(top) > length, "{length} m: sails reach {top} m");
            assert!(
                sail.len() * 2 > m.vertices.len() / 3,
                "{length} m: the sails dominate"
            );
        }
    }

    #[test]
    fn every_yacht_is_its_own_size_and_shape() {
        for seed in [1, 7] {
            let mut lengths: Vec<f64> = designs(seed, YACHT_LENGTH)
                .iter()
                .map(|d| d.length)
                .collect();
            lengths.sort_by(f64::total_cmp);
            assert_eq!(lengths.len(), BOATS);
            assert!(lengths[BOATS - 1] / lengths[0] > 2.0, "{lengths:?}");
            for w in lengths.windows(2) {
                assert!(w[1] - w[0] > 0.5, "{lengths:?}");
            }
            let models = build_models(seed, Water::Sea);
            assert_eq!(models.len(), 2 * YACHTS + 1);
            let road = level().model(seed).unwrap();
            let mut used: Vec<usize> = Sea::new(road.main_road(), seed)
                .poses()
                .iter()
                .filter(|&&(m, _)| m < BEAM)
                .map(|(m, _)| m % YACHTS)
                .collect();
            used.sort_unstable();
            used.dedup();
            assert_eq!(used.len(), BOATS, "each boat has its own yacht");
        }
    }

    #[test]
    fn every_boat_heels_away_from_the_one_wind() {
        let level = level();
        for seed in [1, 7] {
            let models = level.model(seed).unwrap();
            let mut sea = Sea::new(models.main_road(), seed);
            let mut sides = [0, 0];
            for _ in 0..60 {
                sea.step(60.0);
                for (b, (m, pose)) in sea.boats.iter().zip(sea.poses()) {
                    let forward = DVec2::from_angle(pose.angle);
                    let across = sea.wind.dot(DVec2::new(forward.y, -forward.x));
                    // The sails are out on the side the wind blows to.
                    assert_eq!(m < YACHTS, across >= 0.0, "seed {seed}: model {m}");
                    // Leaning that way, give or take the swell's roll.
                    let swell = b.roll.0;
                    assert!(pose.roll * across.signum() > -swell - 1e-9, "seed {seed}");
                    assert!(pose.roll.abs() <= b.heel + swell + 1e-9);
                    sides[usize::from(m < YACHTS)] += 1;
                }
            }
            assert!(
                sides[0] > 0 && sides[1] > 0,
                "seed {seed}: both tacks {sides:?}"
            );
        }
    }

    #[test]
    fn boats_carry_their_lamps_and_bulbs() {
        use crate::mesh::StarKind;
        let level = level();
        let models = level.model(7).unwrap();
        let mut sea = Sea::new(models.main_road(), 7);
        let before = sea.lamps().to_vec();
        let of = |kind: StarKind| {
            before
                .iter()
                .filter(|s| s.kind == kind as u8 as f32)
                .collect::<Vec<_>>()
        };
        let lamps = of(StarKind::Lamp);
        assert_eq!(lamps.len(), BOATS * 4, "two sidelights, stern and masthead");
        for colour in [0.0, 1.0, 2.0] {
            assert!(lamps.iter().any(|s| s.pad[0] == colour), "colour {colour}");
        }
        let bulbs = of(StarKind::Bulb);
        assert!(bulbs.len() > BOATS * 30, "{} bulbs", bulbs.len());
        for colour in [1.0, 2.0, 3.0] {
            assert!(bulbs.iter().any(|s| s.pad[0] == colour), "colour {colour}");
        }
        assert!(
            bulbs.iter().all(|s| s.pad[0] != 0.0),
            "red, green and yellow only"
        );
        sea.step(60.0);
        let boats: Vec<DVec2> = sea.poses()[..BOATS]
            .iter()
            .map(|(_, p)| p.position)
            .collect();
        for (a, b) in before.iter().zip(sea.lamps()) {
            assert_ne!(a.pos, b.pos, "the lights sail with the boats");
            let p = DVec2::new(f64::from(b.pos[0]), f64::from(b.pos[1]));
            let near = boats.iter().map(|q| q.distance(p)).fold(f64::MAX, f64::min);
            assert!(near < YACHT_LENGTH.1, "a light {near} m from every boat");
            assert!(b.pos[2] > 0.0, "above the water");
        }
    }

    #[test]
    fn the_beam_fades_out_and_carries_its_lamp_value() {
        let beam = beam();
        assert!(!beam.vertices.is_empty());
        for v in &beam.vertices {
            assert_eq!(v.blink, BEAM_BLINK);
            let r = f64::from(v.pos[1].abs());
            assert!(v.alpha <= BEAM_ALPHA);
            if r > BEAM_LENGTH * 0.5 {
                assert_eq!(v.alpha, 0.0);
            }
        }
    }

    #[test]
    fn the_same_seed_builds_the_same_coast() {
        let level = level();
        let models = level.model(6).unwrap();
        let road = models.main_road();
        let points = |seed| -> Vec<[f32; 3]> {
            scenery(road, seed)
                .meshes
                .iter()
                .flat_map(|m| m.vertices.iter().map(|v| v.pos))
                .collect()
        };
        assert_eq!(points(6), points(6));
        assert_ne!(points(6), points(7));
    }
}
