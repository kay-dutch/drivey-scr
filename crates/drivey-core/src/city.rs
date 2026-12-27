//! The City's towers made lived-in: a grid of windows on every face that
//! light up room by room at dusk (the shader picks which, per window, from
//! its place on a world grid), and rooftops that break the skyline: water
//! tanks, plant rooms, setbacks, antennas and spires, with red aircraft
//! lights on the tall ones.  Built from the level's own cityscape towers;
//! one dark tone, like them, by day.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::level::Level;
use crate::mesh::{MeshData, Scenery, Star};
use crate::shapes::{Mesh, range};
use crate::train::WINDOW_BLINK;

mod lowrise;
pub use lowrise::blocks;

/// Whether `level` gets the City's windows and rooftops.
pub fn runs_on(level: &Level) -> bool {
    level.name == "The City"
}

/// One of the cityscape's towers: a square block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tower {
    /// Its centre on the ground.
    pub centre: DVec2,
    /// The side of its square, metres.
    pub width: f64,
    /// Its height, metres.
    pub height: f64,
}

/// The [`Vertex::blink`](crate::mesh::Vertex::blink) value of a tower's
/// window (the shader's code 238): the tower's own dark by day; after
/// sunset in the Cartoon look lit or not, warm or cool, each window by its
/// own cell of the world grid [`WINDOW_CELL`].
pub const CITY_WINDOW_BLINK: f32 = 238.0 / 255.0;

/// Whether the towers get their lit windows.
const WINDOWS: bool = true;

/// The world grid the windows sit in, metres across and up (the shader's
/// copy of it picks each window's light by its cell): towers stand on a
/// 90 m grid with 24 m sides, so their faces run along cell edges.
pub const WINDOW_CELL: (f64, f64) = (3.0, 1.75);
/// A window's share of its cell, across and up, and how far it stands off
/// the face (metres).
const WINDOW_SIZE: (f64, f64) = (0.85, 0.3);
const WINDOW_OFF: f64 = 0.05;
/// Only the windows that light at night are built, in runs along a
/// floor: the chance a run starts at a cell, and its length in cells.
const RUN_START: f64 = 0.12;
const RUN_CELLS: (usize, usize) = (1, 4);

/// The towers' tone (the level's ground shade), for what is added to them.
const SHADE: f64 = 0.05;
/// Towers at least this tall count as tall: setbacks, masts, spires, red
/// lights, lit crowns.
const TALL: f64 = 50.0;
/// Nothing on the roofs reaches above this, metres, so that what flies
/// over the City clears it all.
pub const SKY_CLEAR: f64 = 98.0;
/// The red aircraft lights' size, metres.
const RED_LIGHT: f32 = 1.6;

/// The windows and rooftops for `towers`, the same for the same `seed`.
pub fn scenery(towers: &[Tower], seed: u64) -> Scenery {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0xC17E);
    let mut lit = fastrand::Rng::with_seed(seed ^ 0x9A11);
    let mut meshes = Vec::new();
    let mut lamps = Vec::new();
    for tower in towers {
        if WINDOWS {
            meshes.push(windows(tower, &mut lit));
        }
        meshes.push(rooftop(tower, &mut rng, &mut lamps));
    }
    Scenery {
        meshes,
        lanterns: lamps,
        garlands: Vec::new(),
        rock: Vec::new(),
    }
}

/// The windows lit at night on the four faces of `tower`: runs of
/// neighbouring windows along a floor, each window in its own cell.
fn windows(tower: &Tower, rng: &mut fastrand::Rng) -> MeshData {
    let mut m = Mesh::new(SHADE);
    let half = DVec2::splat(tower.width / 2.0);
    box_windows(
        &mut m,
        (tower.centre - half, tower.centre + half),
        tower.height,
        0.0,
        rng,
    );
    m.finish()
}

/// Into `m`, the windows lit at night on the four faces of the box over
/// the rectangle `(lo, hi)` (its corners on the window grid), `height`
/// metres tall, on the floors from `from` metres up: runs of neighbouring
/// windows along a floor, each window in its own cell.
fn box_windows(
    m: &mut Mesh,
    (lo, hi): (DVec2, DVec2),
    height: f64,
    from: f64,
    rng: &mut fastrand::Rng,
) {
    let (cw, ch) = WINDOW_CELL;
    let floors = (height / ch).floor() as usize;
    let (w, h) = (cw * WINDOW_SIZE.0 / 2.0, ch * WINDOW_SIZE.1 / 2.0);
    let size = hi - lo;
    // Each face: a point at its left end, the way along it, its outward
    // normal, its length.
    let faces = [
        (lo, DVec2::X, -DVec2::Y, size.x),
        (DVec2::new(hi.x, lo.y), DVec2::Y, DVec2::X, size.y),
        (hi, -DVec2::X, DVec2::Y, size.x),
        (DVec2::new(lo.x, hi.y), -DVec2::Y, -DVec2::X, size.y),
    ];
    for (start, along, out, length) in faces {
        let across = (length / cw).round().max(1.0) as usize;
        let base = start + out * WINDOW_OFF;
        for floor in 0..floors {
            let z = (floor as f64 + 0.55) * ch;
            if z < from {
                continue;
            }
            let mut run = 0;
            for i in 0..across {
                if run == 0 && rng.f64() < RUN_START {
                    run = rng.usize(RUN_CELLS.0..=RUN_CELLS.1);
                }
                if run == 0 {
                    continue;
                }
                run -= 1;
                let c = base + along * ((i as f64 + 0.5) * cw);
                let (a, b) = (c - along * w, c + along * w);
                m.quad_blink(
                    [
                        a.extend(z - h),
                        b.extend(z - h),
                        b.extend(z + h),
                        a.extend(z + h),
                    ],
                    CITY_WINDOW_BLINK,
                );
            }
        }
    }
}

/// What stands on `tower`'s roof, and its red lights in `lamps`.
fn rooftop(tower: &Tower, rng: &mut fastrand::Rng, lamps: &mut Vec<Star>) -> MeshData {
    let mut m = Mesh::new(SHADE);
    let (c, half, top) = (tower.centre, tower.width / 2.0, tower.height);
    let red = |lamps: &mut Vec<Star>, p: DVec3| lamps.push(Star::lamp(p, RED_LIGHT, 1));
    if tower.height >= TALL {
        // A setback: a narrower block on top, now and then a second.
        let mut roof = top;
        let mut side = half;
        if rng.f64() < 0.5 {
            let steps = if rng.f64() < 0.4 { 2 } else { 1 };
            for _ in 0..steps {
                side *= range(rng, (0.55, 0.75));
                let rise = range(rng, (5.0, 11.0));
                block(&mut m, c, side, roof, roof + rise);
                roof += rise;
            }
        }
        // A lit crown band just under the main roof on some.
        if rng.f64() < 0.3 {
            crown(&mut m, c, half + WINDOW_OFF * 2.0, top - 1.6, top - 0.6);
        }
        // Red lights at the main roof's corners.
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            red(
                lamps,
                (c + DVec2::new(x, y) * (half - 0.4)).extend(top + 0.6),
            );
        }
        // A spire or a mast on top, its tip lit red.
        let pick = rng.f64();
        let room = SKY_CLEAR - 1.0 - roof;
        if pick < 0.25 && room > 6.0 {
            let tall = range(rng, (12.0, 24.0)).min(room);
            spire(&mut m, c, side * 0.5, roof, roof + tall);
            red(lamps, c.extend(roof + tall + 0.5));
        } else if pick < 0.8 && room > 6.0 {
            let tall = range(rng, (10.0, 20.0)).min(room);
            mast(&mut m, c, roof, roof + tall);
            red(lamps, c.extend(roof + tall + 0.4));
        }
    } else {
        // Lower blocks: a water tank on legs, a plant room, or both.
        let spot = |rng: &mut fastrand::Rng, keep: f64| {
            c + DVec2::new(
                range(rng, (-half + keep, half - keep)),
                range(rng, (-half + keep, half - keep)),
            )
        };
        if rng.f64() < 0.45 {
            let at = spot(rng, 4.0);
            water_tank(&mut m, at, top, range(rng, (1.6, 2.4)));
        }
        if rng.f64() < 0.4 {
            let at = spot(rng, 4.0);
            let (s, h) = (range(rng, (1.8, 3.0)), range(rng, (2.5, 3.5)));
            block(&mut m, at, s, top, top + h);
        }
        if rng.f64() < 0.15 {
            let at = spot(rng, 2.0);
            mast(&mut m, at, top, top + range(rng, (4.0, 8.0)));
        }
    }
    m.finish()
}

/// A square block of half-side `side` about `c`, from `z0` up to `z1`,
/// capped.
fn block(m: &mut Mesh, c: DVec2, side: f64, z0: f64, z1: f64) {
    let ring = |z: f64| {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|&(x, y)| (c + DVec2::new(x, y) * side).extend(z))
            .collect::<Vec<_>>()
    };
    m.rings(&[ring(z0), ring(z1)]);
}

/// A band round a block of half-side `side` about `c`, from `z0` to `z1`,
/// glowing warm after sunset.
fn crown(m: &mut Mesh, c: DVec2, side: f64, z0: f64, z1: f64) {
    let corners: Vec<DVec2> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .map(|&(x, y)| c + DVec2::new(x, y) * side)
        .collect();
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        m.quad_blink(
            [a.extend(z0), b.extend(z0), b.extend(z1), a.extend(z1)],
            WINDOW_BLINK,
        );
    }
}

/// A square spire of half-side `side` at its foot about `c`, tapering
/// from `z0` to a point at `z1`.
fn spire(m: &mut Mesh, c: DVec2, side: f64, z0: f64, z1: f64) {
    let ring = |z: f64, k: f64| {
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .iter()
            .map(|&(x, y)| (c + DVec2::new(x, y) * side * k).extend(z))
            .collect::<Vec<_>>()
    };
    let h = z1 - z0;
    m.rings(&[
        ring(z0, 1.0),
        ring(z0 + h * 0.15, 0.85),
        ring(z0 + h * 0.6, 0.35),
        ring(z1, 0.02),
    ]);
}

/// A thin lattice mast at `c` from `z0` to `z1`, with stays.
fn mast(m: &mut Mesh, c: DVec2, z0: f64, z1: f64) {
    m.tube(c.extend(z0), c.extend(z1), 0.25, 4, false);
    let h = z1 - z0;
    for k in 0..3 {
        let a = f64::from(k) * TAU / 3.0;
        let foot = (c + DVec2::from_angle(a) * h * 0.3).extend(z0);
        m.wire(foot, c.extend(z0 + h * 0.7), 0.04, 0.0);
    }
}

/// A round wooden water tank of `radius` on four legs, at `c` on a roof
/// at `z`, with a conical lid.
fn water_tank(m: &mut Mesh, c: DVec2, z: f64, radius: f64) {
    let legs = 2.4;
    for k in 0..4 {
        let a = TAU / 8.0 + f64::from(k) * TAU / 4.0;
        let foot = c + DVec2::from_angle(a) * radius * 0.8;
        m.tube(foot.extend(z), foot.extend(z + legs), 0.12, 4, false);
    }
    let sides = 12;
    let ring = |r: f64, h: f64| {
        (0..sides)
            .map(|i| {
                let a = f64::from(i) * TAU / f64::from(sides);
                (c + DVec2::from_angle(a) * r).extend(h)
            })
            .collect::<Vec<_>>()
    };
    let body = radius * 1.6;
    m.cap(&ring(radius, z + legs));
    m.rings(&[
        ring(radius, z + legs),
        ring(radius, z + legs + body),
        ring(radius * 1.05, z + legs + body + 0.1),
        ring(0.15, z + legs + body + radius * 0.6),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn towers() -> Vec<Tower> {
        [18.0, 30.0, 72.0, 72.0, 30.0]
            .iter()
            .enumerate()
            .map(|(i, &height)| Tower {
                centre: DVec2::new(90.0 * i as f64, -90.0),
                width: 24.0,
                height,
            })
            .collect()
    }

    #[test]
    fn lit_windows_come_in_runs_inside_their_cells() {
        let t = towers();
        let windows = windows(&t[2], &mut fastrand::Rng::with_seed(4));
        // 72 m: 41 floors, 8 cells a face, 4 faces, 6 vertices a window.
        let all = 41 * 8 * 4 * 6;
        let n = windows.vertices.len();
        assert!(
            n.is_multiple_of(6) && n > all / 8 && n < all / 2,
            "{n} of {all}"
        );
        let (cw, ch) = WINDOW_CELL;
        for tri in windows.vertices.chunks(3) {
            // A triangle's corners all fall in one cell of the grid.
            let cell = |v: &crate::mesh::Vertex| {
                let p = DVec3::from(v.pos.map(f64::from));
                (
                    (p.x / cw).floor() as i64,
                    (p.y / cw).floor() as i64,
                    (p.z / ch).floor() as i64,
                )
            };
            assert!(tri.iter().all(|v| v.blink == CITY_WINDOW_BLINK));
            assert!(tri.iter().all(|v| cell(v) == cell(&tri[0])));
            assert!(tri.iter().all(|v| f64::from(v.pos[2]) < t[2].height));
        }
    }

    #[test]
    fn tall_towers_carry_red_lights_and_the_skyline_rises() {
        let t = towers();
        let s = scenery(&t, 2);
        assert!(s.lanterns.len() >= 8, "{} red lights", s.lanterns.len());
        for lamp in &s.lanterns {
            assert!(lamp.pos[2] > 50.0);
        }
        // Nothing reaches up into the helicopter's sky.
        for m in &s.meshes {
            assert!(m.vertices.iter().all(|v| f64::from(v.pos[2]) <= SKY_CLEAR));
        }
        // Something stands above some roof.
        let per_tower = 1 + usize::from(WINDOWS);
        let above = s
            .meshes
            .iter()
            .skip(per_tower - 1)
            .step_by(per_tower)
            .zip(&t)
            .any(|(m, tower)| {
                m.vertices
                    .iter()
                    .any(|v| f64::from(v.pos[2]) > tower.height + 1.0)
            });
        assert!(above);
    }

    #[test]
    fn the_same_seed_builds_the_same_city() {
        let (a, b) = (scenery(&towers(), 5), scenery(&towers(), 5));
        assert_eq!(a.meshes, b.meshes);
        assert_eq!(a.lanterns, b.lanterns);
    }
}
