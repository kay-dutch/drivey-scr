//! The City's low-rise blocks: between the towers, every cell of the
//! cityscape's grid is a street block of two- to eight-storey buildings
//! round its edges (round the tower, where it has one), each lot its own
//! frontage, depth and height, a few left open.  Their windows light at
//! dusk like the towers', and some ground floors are lit shopfronts.  They
//! keep clear of the highway and its signs.

use glam::DVec2;

use super::{Tower, WINDOW_CELL, box_windows};
use crate::level::Cityscape;
use crate::mesh::Scenery;
use crate::road::Road;
use crate::shapes::{Line, Mesh, range};
use crate::train::WINDOW_BLINK;

/// The street round each block, metres.
const STREET: f64 = 12.0;
/// A lot's frontage and depth, in cells of the window grid (3 m), so that
/// its windows fall in whole cells.
const FRONT: (usize, usize) = (4, 8);
const DEPTH: (usize, usize) = (4, 7);
/// A storey's height and how many a building has.
const STOREY: f64 = 3.5;
const STOREYS: (usize, usize) = (2, 8);
/// How far every part of a block keeps from the highway's centre line,
/// clear of its signs and billboards, and from a tower's walls, metres.
const ROAD_CLEAR: f64 = 26.0;
const TOWER_CLEAR: f64 = 3.0;
/// The chance a lot is left open, and that a building's ground floor is a
/// lit shopfront.
const OPEN: f64 = 0.12;
const SHOP: f64 = 0.45;
/// A shopfront's margin at either end, and its bottom and top, metres.
const SHOP_MARGIN: f64 = 1.0;
const SHOP_Z: (f64, f64) = (0.3, 1.6);
/// The height the windows over a shopfront start from, metres.
const ABOVE_SHOP: f64 = 3.0;
/// The blocks' tones: a little lighter or darker block by block, so that
/// they show apart from each other and from the towers.
const SHADES: (f64, f64) = (0.04, 0.11);

/// One building's footprint and the way its street front faces.
struct Lot {
    lo: DVec2,
    hi: DVec2,
    /// Its outward normal on the street side.
    street: DVec2,
}

/// The low-rise blocks of the cityscape `city` round the highway `road`,
/// round `towers`, the same for the same `seed`.
pub fn blocks(city: &Cityscape, road: &Road, towers: &[Tower], seed: u64) -> Scenery {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0xB10C);
    let mut lit = fastrand::Rng::with_seed(seed ^ 0x5409);
    let line = Line::new(road);
    let pitch = |s: f64| if s <= 0.0 { 100.0 } else { s };
    let (sx, sy) = (pitch(city.row_spacing), pitch(city.column_spacing));
    let cell = WINDOW_CELL.0;
    let mut meshes = Vec::new();
    let mut x = -city.radius;
    while x < city.radius {
        let mut y = -city.radius;
        while y < city.radius {
            let c = DVec2::new(x, y);
            if c.length() < city.radius {
                let tower = towers
                    .iter()
                    .find(|t| t.centre.distance(c) < 1.0)
                    .map(|t| t.width / 2.0 + TOWER_CLEAR);
                // The block's half sides, on the window grid.
                let half = DVec2::new(
                    ((sx - STREET) / 2.0 / cell).floor() * cell,
                    ((sy - STREET) / 2.0 / cell).floor() * cell,
                );
                let lots = block(c, half, tower, &mut rng);
                let mut body = Mesh::new(range(&mut rng, SHADES));
                let mut glass = Mesh::new(SHADES.0);
                for lot in lots {
                    let corners = [
                        lot.lo,
                        lot.hi,
                        DVec2::new(lot.lo.x, lot.hi.y),
                        DVec2::new(lot.hi.x, lot.lo.y),
                        (lot.lo + lot.hi) / 2.0,
                    ];
                    if rng.f64() < OPEN || corners.iter().any(|&p| line.distance(p) < ROAD_CLEAR) {
                        continue;
                    }
                    let height = STOREY * rng.usize(STOREYS.0..=STOREYS.1) as f64;
                    building(&mut body, &lot, height);
                    let shop = rng.f64() < SHOP;
                    if shop {
                        shopfront(&mut glass, &lot);
                    }
                    let from = if shop { ABOVE_SHOP } else { 0.0 };
                    box_windows(&mut glass, (lot.lo, lot.hi), height, from, &mut lit);
                }
                for m in [body.finish(), glass.finish()] {
                    if !m.vertices.is_empty() {
                        meshes.push(m);
                    }
                }
            }
            y += sy;
        }
        x += sx;
    }
    Scenery {
        meshes,
        lanterns: Vec::new(),
        garlands: Vec::new(),
        rock: Vec::new(),
    }
}

/// The lots round the edges of the block centred on `c` with half sides
/// `half`, leaving `tower` (its half side and clearance) free in the
/// middle: a row along the south and north sides the block's whole width,
/// and along the west and east sides between them.
fn block(c: DVec2, half: DVec2, tower: Option<f64>, rng: &mut fastrand::Rng) -> Vec<Lot> {
    let cell = WINDOW_CELL.0;
    // The deepest a row may be: clear of the tower, and of the row across.
    let room = |h: f64| {
        let free = tower.map_or(h, |t| h - t);
        ((free.min(h * 0.6) / cell).floor() as usize).max(DEPTH.0)
    };
    let depth = |rng: &mut fastrand::Rng, h: f64| {
        rng.usize(DEPTH.0..=DEPTH.1.min(room(h)).max(DEPTH.0)) as f64 * cell
    };
    let (ds, dn) = (depth(rng, half.y), depth(rng, half.y));
    let (dw, de) = (depth(rng, half.x), depth(rng, half.x));
    let lo = c - half;
    let hi = c + half;
    let mut lots = Vec::new();
    // Cuts `from..to` along one axis into frontages, a last short piece
    // joining the lot before it.
    let cut = |from: f64, to: f64, rng: &mut fastrand::Rng| -> Vec<(f64, f64)> {
        let mut pieces = Vec::new();
        let mut at = from;
        while to - at > 0.5 {
            let mut front = rng.usize(FRONT.0..=FRONT.1) as f64 * cell;
            if to - (at + front) < FRONT.0 as f64 * cell {
                front = to - at;
            }
            pieces.push((at, at + front));
            at += front;
        }
        pieces
    };
    for (a, b) in cut(lo.x, hi.x, rng) {
        lots.push(Lot {
            lo: DVec2::new(a, lo.y),
            hi: DVec2::new(b, lo.y + ds),
            street: -DVec2::Y,
        });
    }
    for (a, b) in cut(lo.x, hi.x, rng) {
        lots.push(Lot {
            lo: DVec2::new(a, hi.y - dn),
            hi: DVec2::new(b, hi.y),
            street: DVec2::Y,
        });
    }
    for (a, b) in cut(lo.y + ds, hi.y - dn, rng) {
        lots.push(Lot {
            lo: DVec2::new(lo.x, a),
            hi: DVec2::new(lo.x + dw, b),
            street: -DVec2::X,
        });
    }
    for (a, b) in cut(lo.y + ds, hi.y - dn, rng) {
        lots.push(Lot {
            lo: DVec2::new(hi.x - de, a),
            hi: DVec2::new(hi.x, b),
            street: DVec2::X,
        });
    }
    lots
}

/// Into `m`, a flat-roofed building over `lot`, `height` metres tall.
fn building(m: &mut Mesh, lot: &Lot, height: f64) {
    let ring = |z: f64| {
        vec![
            lot.lo.extend(z),
            DVec2::new(lot.hi.x, lot.lo.y).extend(z),
            lot.hi.extend(z),
            DVec2::new(lot.lo.x, lot.hi.y).extend(z),
        ]
    };
    m.rings(&[ring(0.0), ring(height)]);
}

/// Into `m`, a lit shopfront along `lot`'s street side.
fn shopfront(m: &mut Mesh, lot: &Lot) {
    let s = lot.street;
    // The street side's two ends, left to right seen from the street.
    let (a, b) = if s.y < 0.0 {
        (lot.lo, DVec2::new(lot.hi.x, lot.lo.y))
    } else if s.y > 0.0 {
        (lot.hi, DVec2::new(lot.lo.x, lot.hi.y))
    } else if s.x < 0.0 {
        (DVec2::new(lot.lo.x, lot.hi.y), lot.lo)
    } else {
        (DVec2::new(lot.hi.x, lot.lo.y), lot.hi)
    };
    let along = (b - a).normalize_or(DVec2::X);
    let (a, b) = (
        a + along * SHOP_MARGIN + s * 0.05,
        b - along * SHOP_MARGIN + s * 0.05,
    );
    m.quad_blink(
        [
            a.extend(SHOP_Z.0),
            b.extend(SHOP_Z.0),
            b.extend(SHOP_Z.1),
            a.extend(SHOP_Z.1),
        ],
        WINDOW_BLINK,
    );
}

/// The vertices of `mesh` that stand above `height`, for tests.
#[cfg(test)]
fn above(mesh: &crate::mesh::MeshData, height: f64) -> usize {
    mesh.vertices
        .iter()
        .filter(|v| f64::from(v.pos[2]) > height)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city() -> (crate::level::Level, Road, Vec<Tower>) {
        let level =
            crate::level::Level::parse(include_str!("../../../../levels/City.html")).unwrap();
        let models = level.model(1).unwrap();
        let road = models.main_road().clone();
        let towers = (0..10)
            .map(|i| Tower {
                centre: DVec2::new(90.0 * f64::from(i) - 450.0, 540.0),
                width: 24.0,
                height: 72.0,
            })
            .collect();
        (level, road, towers)
    }

    fn cityscape(level: &crate::level::Level) -> &Cityscape {
        level
            .items
            .iter()
            .find_map(|item| match item {
                crate::level::Item::Cityscape(c) => Some(c),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn blocks_fill_the_city_clear_of_the_road_and_the_towers() {
        let (level, road, towers) = city();
        let s = blocks(cityscape(&level), &road, &towers, 3);
        assert!(s.meshes.len() > 200, "{} meshes", s.meshes.len());
        let line = Line::new(&road);
        for m in &s.meshes {
            assert_eq!(above(m, STOREY * STOREYS.1 as f64 + 0.01), 0);
            for v in &m.vertices {
                let p = DVec2::new(f64::from(v.pos[0]), f64::from(v.pos[1]));
                assert!(line.distance(p) > ROAD_CLEAR - 4.0, "{p} by the road");
                for t in &towers {
                    let d = (p - t.centre).abs();
                    assert!(d.max_element() > t.width / 2.0 + 0.5, "{p} in a tower");
                }
            }
        }
    }

    #[test]
    fn lots_tile_the_block_edges_on_the_window_grid() {
        let mut rng = fastrand::Rng::with_seed(9);
        for tower in [None, Some(15.0)] {
            let lots = block(
                DVec2::new(90.0, -180.0),
                DVec2::splat(39.0),
                tower,
                &mut rng,
            );
            assert!(lots.len() >= 8);
            for (i, a) in lots.iter().enumerate() {
                for v in [a.lo.x, a.lo.y, a.hi.x, a.hi.y] {
                    let k = v / WINDOW_CELL.0;
                    assert!((k - k.round()).abs() < 1e-9, "{v} off the grid");
                }
                assert!(a.hi.x - a.lo.x >= 12.0 - 1e-9 && a.hi.y - a.lo.y >= 12.0 - 1e-9);
                if let Some(t) = tower {
                    // Clear of the tower and its margin.
                    let c = DVec2::new(90.0, -180.0);
                    let inside = a.lo.x < c.x + t
                        && c.x - t < a.hi.x
                        && a.lo.y < c.y + t
                        && c.y - t < a.hi.y;
                    assert!(!inside, "a lot on the tower");
                }
                for b in &lots[i + 1..] {
                    let overlap = a.lo.x < b.hi.x - 1e-9
                        && b.lo.x < a.hi.x - 1e-9
                        && a.lo.y < b.hi.y - 1e-9
                        && b.lo.y < a.hi.y - 1e-9;
                    assert!(!overlap, "lots overlap");
                }
            }
        }
    }
}
