//! Holiday lights: strings of small bulbs along what a level already has
//! (tower corners and roofs, building tops, rails, bridge spans, cliff
//! tops, garlands between posts), shown around Christmas and New Year at
//! night.
//! Each level picks what to light by its items' ids; the bulbs are placed
//! once, with the level, and the renderer decides when they show.

use std::collections::HashMap;

use glam::{DVec2, DVec3};

use super::Model;
use crate::level::{Item, Level};
use crate::mesh::Star;

/// The spacing and size of the bulbs strung along the lines a level's
/// scenery made in code gives (the coast's cliff top).
pub(super) const GARLAND_SPACING: f64 = 1.5;
pub(super) const GARLAND_SIZE: f64 = 0.3;

/// How an item's models are lit.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Treatment {
    /// Bulbs along the top outline of every polygon, `spacing` metres
    /// apart; `coloured`: red, green and yellow in turn, else warm white.
    Top {
        spacing: f64,
        size: f64,
        coloured: bool,
    },
    /// Towers: bulbs up every corner and around the roof.
    Towers { spacing: f64, size: f64 },
    /// A garland hanging between one part and the next along the road,
    /// sagging `sag` metres in the middle.
    Garland { spacing: f64, size: f64, sag: f64 },
}

/// What `level` lights of `item`, if anything.
fn treatment(level: &Level, item: &Item) -> Option<Treatment> {
    let id = match item {
        Item::Shape(s) => s.id.as_deref(),
        Item::Feature(f) => f.id.as_deref(),
        Item::Cityscape(_) => Some("cityscape"),
        Item::Clouds(_) => None,
    }?;
    Some(match (level.name.as_str(), id) {
        ("The City", "cityscape") => Treatment::Towers {
            spacing: 2.5,
            size: 0.6,
        },
        ("The Industrial Zone", "overpassSpans") => Treatment::Top {
            spacing: 1.5,
            size: 0.3,
            coloured: true,
        },
        ("The Industrial Zone", "buildings" | "smokestack2") => Treatment::Top {
            spacing: 2.0,
            size: 0.4,
            coloured: false,
        },
        ("Overpass", "railsTop") => Treatment::Top {
            spacing: 1.0,
            size: 0.16,
            coloured: true,
        },
        ("The Deep Dark Night", "posts") => Treatment::Garland {
            spacing: 1.0,
            size: 0.16,
            sag: 0.3,
        },
        _ => return None,
    })
}

/// The bulbs for `item`, modelled as `models`.
pub(super) fn lights(level: &Level, item: &Item, models: &[Model], out: &mut Bulbs) {
    let Some(treatment) = treatment(level, item) else {
        return;
    };
    out.coloured = matches!(treatment, Treatment::Top { coloured: true, .. });
    for model in models {
        for polygon in model.groups.iter().flatten() {
            let points: Vec<DVec3> = polygon
                .iter()
                .map(|p| (p.truncate() * model.scale).extend(p.z + model.y))
                .collect();
            if points.len() < 2 {
                continue;
            }
            match treatment {
                Treatment::Top { spacing, size, .. } => {
                    outline(&points, model.height, spacing, size, out);
                }
                Treatment::Towers { spacing, size } => {
                    outline(&points, model.height, spacing, size, out);
                    corners(&points, model.height, spacing, size, out);
                }
                Treatment::Garland { .. } => {}
            }
        }
        if let Treatment::Garland { spacing, size, sag } = treatment {
            garlands(model, spacing, size, sag, out);
        }
    }
}

/// The xy bounding box of `points`.
fn bounds(points: &[DVec3]) -> (DVec2, DVec2) {
    points.iter().fold(
        (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN)),
        |(lo, hi), p| (lo.min(p.truncate()), hi.max(p.truncate())),
    )
}

/// The centre of `points` in xy, at the lowest of their heights.
fn centre(points: &[DVec3]) -> DVec3 {
    let (lo, hi) = bounds(points);
    let z = points.iter().map(|p| p.z).fold(f64::MAX, f64::min);
    ((lo + hi) / 2.0).extend(z)
}

/// Bulbs every `spacing` metres around the closed outline `points` lifted
/// by `height`, sitting on the edge.
fn outline(points: &[DVec3], height: f64, spacing: f64, size: f64, out: &mut Bulbs) {
    let lift = DVec3::Z * (height + size / 2.0);
    let mut carry = 0.0;
    for i in 0..points.len() {
        let a = points[i] + lift;
        let b = points[(i + 1) % points.len()] + lift;
        let length = a.distance(b);
        let mut s = carry;
        while s < length {
            out.add(a.lerp(b, s / length), size);
            s += spacing;
        }
        carry = s - length;
    }
}

/// Bulbs up each corner of the outline `points` (where it turns by more
/// than 45°), from the ground to `height`, just outside the corner.
fn corners(points: &[DVec3], height: f64, spacing: f64, size: f64, out: &mut Bulbs) {
    let middle = centre(points);
    let n = points.len();
    for i in 0..n {
        let (before, here, after) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        let (u, v) = (
            (here - before).truncate().normalize_or_zero(),
            (after - here).truncate().normalize_or_zero(),
        );
        if u.dot(v) > std::f64::consts::FRAC_1_SQRT_2 {
            continue;
        }
        let outward = (here - middle).truncate().normalize_or_zero() * size;
        let base = here + outward.extend(0.0);
        let mut z = spacing;
        while z < height {
            out.add(base + DVec3::Z * z, size);
            z += spacing;
        }
    }
}

/// Garlands from the top of each of `model`'s parts to the next one's
/// along the road, sagging `sag` metres in the middle (none across the
/// long gap where the road's loop closes).
fn garlands(model: &Model, spacing: f64, size: f64, sag: f64, out: &mut Bulbs) {
    let tops: Vec<DVec3> = model
        .groups
        .iter()
        .flatten()
        .map(|polygon| {
            let points: Vec<DVec3> = polygon
                .iter()
                .map(|p| (p.truncate() * model.scale).extend(p.z + model.y))
                .collect();
            centre(&points) + DVec3::Z * model.height
        })
        .collect();
    let gaps: Vec<f64> = tops.windows(2).map(|w| w[0].distance(w[1])).collect();
    let mut sorted = gaps.clone();
    sorted.sort_by(f64::total_cmp);
    let Some(&usual) = sorted.get(sorted.len() / 2) else {
        return;
    };
    for (pair, &gap) in tops.windows(2).zip(&gaps) {
        if gap > usual * 1.5 {
            continue;
        }
        let count = (gap / spacing).round().max(1.0) as usize;
        for k in 0..count {
            let s = k as f64 / count as f64;
            let p = pair[0].lerp(pair[1], s) - DVec3::Z * (sag * 4.0 * s * (1.0 - s));
            out.add(p, size);
        }
    }
}

/// Bulbs being placed, keeping any two at least a little apart (a thin
/// rail's two edges, or two outlines that touch, make one string).
#[derive(Debug, Default)]
pub(super) struct Bulbs {
    stars: Vec<Star>,
    /// Whether the bulbs being added are coloured: red, green and yellow
    /// in turn along the string.
    coloured: bool,
    /// Coloured bulbs added so far, for the turn.
    colours: u32,
    cells: HashMap<[i64; 3], Vec<usize>>,
}

impl Bulbs {
    /// Add a bulb `size` metres across at `p`, unless another is nearer
    /// than half its spacing (taken as its size).
    fn add(&mut self, p: DVec3, size: f64) {
        let gap = size * 1.5;
        let cell = |v: f64| (v / gap).floor() as i64;
        let key = [cell(p.x), cell(p.y), cell(p.z)];
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let near = [key[0] + dx, key[1] + dy, key[2] + dz];
                    if let Some(list) = self.cells.get(&near)
                        && list.iter().any(|&i| {
                            let q = self.stars[i].pos;
                            DVec3::new(q[0].into(), q[1].into(), q[2].into()).distance(p) < gap
                        })
                    {
                        return;
                    }
                }
            }
        }
        let index = self.stars.len();
        // The bulb's colour for the shader: 0 warm white, 1 red, 2 green,
        // 3 yellow.
        let colour = if self.coloured {
            self.colours += 1;
            (self.colours - 1) % 3 + 1
        } else {
            0
        };
        self.stars.push(Star::bulb(p, size as f32, colour));
        self.cells.entry(key).or_default().push(index);
    }

    /// Warm white bulbs `size` metres across, `spacing` metres apart along
    /// the polyline `line`.
    pub(super) fn along(&mut self, line: &[DVec3], spacing: f64, size: f64) {
        let mut carry = 0.0;
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let length = a.distance(b);
            let mut at = carry;
            while at < length {
                self.add(a.lerp(b, at / length), size);
                at += spacing;
            }
            carry = at - length;
        }
    }

    /// The bulbs placed.
    pub(super) fn into_stars(self) -> Vec<Star> {
        self.stars
    }
}

#[cfg(test)]
mod tests {
    use crate::Level;

    fn lights(name: &str) -> Vec<crate::mesh::Star> {
        Level::builtin(name)
            .unwrap()
            .unwrap()
            .model(1)
            .unwrap()
            .lights
    }

    #[test]
    fn the_open_road_levels_are_lit_and_the_rest_not() {
        for name in [
            "City",
            "IndustrialZone",
            "Overpass",
            "CliffsideBeach",
            "DeepDarkNight",
        ] {
            let bulbs = lights(name);
            assert!(
                (1000..60_000).contains(&bulbs.len()),
                "{name}: {} bulbs",
                bulbs.len()
            );
            assert!(
                bulbs.iter().all(|b| b.pos[2] > 0.0 && b.size > 0.0),
                "{name}: every bulb above the ground"
            );
        }
        for name in ["Tunnel", "StarGate", "WarpGate", "Spectre", "TrainTracks"] {
            assert!(lights(name).is_empty(), "{name} has no holiday lights");
        }
    }

    #[test]
    fn overpasses_red_green_yellow_and_no_poles() {
        let colours = |name| {
            let mut seen = [0usize; 4];
            for b in lights(name) {
                seen[b.pad[0] as usize] += 1;
            }
            seen
        };
        let rails = colours("Overpass");
        assert_eq!(rails[0], 0, "Overpass rails are all coloured");
        assert!(rails[1..].iter().all(|&n| n > 1000), "{rails:?}");
        let industrial = colours("IndustrialZone");
        assert!(industrial[0] > 0 && industrial[1] > 0, "{industrial:?}");
        let city = colours("City");
        assert_eq!(city[1..], [0, 0, 0], "City towers warm white");
        // No bulbs up a street light's pole (8 m left of the road, 15 m
        // tall): the City and Industrial lights are all on buildings,
        // spans and stacks, none on anything thinner than a metre.
        assert!(
            lights("City").iter().all(|b| b.size > 0.5),
            "only the towers' bulbs in the City"
        );
    }

    #[test]
    fn bulbs_keep_apart() {
        let bulbs = lights("Overpass");
        let mut sorted: Vec<[f32; 3]> = bulbs.iter().map(|b| b.pos).collect();
        sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for (i, a) in sorted.iter().enumerate() {
            for b in sorted[i + 1..].iter().take_while(|b| b[0] - a[0] < 0.2) {
                let d = (a[1] - b[1]).hypot(a[2] - b[2]).hypot(a[0] - b[0]);
                assert!(d >= 0.2, "two bulbs {d} m apart at {a:?}");
            }
        }
    }
}
