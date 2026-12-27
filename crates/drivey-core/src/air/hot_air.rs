//! Modern hot-air balloons in deep, bright colours, drifting with the wind
//! over the coast road and Overpass: a round envelope in panels (checks,
//! checkerboards, zigzags, stripes, bands, rainbow rows or stars and
//! stripes), a wicker basket, and a burner whose flame now and then lights
//! the envelope from inside after sunset.

use std::f64::consts::{PI, TAU};

use glam::DVec3;

use super::{bright_blink, glow_blink};
use crate::mesh::MeshData;
use crate::shapes::{Mesh, range};

/// The envelope's greatest radius, metres.
pub(super) const RADIUS: (f64, f64) = (7.0, 9.0);
/// Shade of the basket, burner frame and cables, and the darkest of the
/// envelope's tones (its panels take their own colours in the Cartoon
/// look).
const SHADE: f64 = 0.08;
/// How far below the equator the envelope reaches down to its mouth, and
/// the mouth's radius, each times the radius.
const DEPTH: f64 = 1.25;
const MOUTH: f64 = 0.24;
/// The crown's height above the equator, times the radius.
const CROWN: f64 = 0.98;
/// The basket's side and height, how far above it the burner hangs, and
/// how far above the basket's floor the envelope's mouth is, metres.
const BASKET: f64 = 1.3;
const BASKET_HIGH: f64 = 1.1;
const BURNER: f64 = 1.8;
const MOUTH_Z: f64 = 5.5;
/// The skirt hanging from the mouth, metres.
const SKIRT: f64 = 1.1;
/// A burst of the burner: how long it burns, how long its flame takes to
/// build up and to die away, seconds, and how much it flickers.
const BURN: f64 = 4.0;
const FLAME_UP: f64 = 0.5;
const FLAME_DOWN: f64 = 1.2;
const FLICKER: f64 = 0.25;
/// The envelope's panels round and up, from the mouth to the equator and
/// on to the crown, each drawn as `SUB` by `SUB` facets so that the
/// envelope is round.
const GORES: usize = 16;
const LOWER_ROWS: usize = 8;
const UPPER_ROWS: usize = 6;
const ROWS: usize = LOWER_ROWS + UPPER_ROWS;
const SUB: usize = 2;

/// The envelopes' colours (the shader's bright stripe colours): deep
/// red, orange, golden yellow, lime, emerald, teal, sky blue, royal blue,
/// navy, purple, magenta, pink, then white and black.
pub(super) const COLOURS: usize = 14;
const VIVID: usize = 12;
const RED: usize = 0;
const ORANGE: usize = 1;
const YELLOW: usize = 2;
const GREEN: usize = 4;
const SKY: usize = 6;
const ROYAL: usize = 7;
const NAVY: usize = 8;
const PURPLE: usize = 9;
const WHITE: usize = 12;
const BLACK: usize = 13;

/// How an envelope's panels are coloured.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pattern {
    /// Many colours in diagonal checks: `step` colours on per row.
    Checks { step: usize },
    /// Two colours in a checkerboard.
    Checkerboard,
    /// Gores in turn.
    Stripes,
    /// Zigzag bands round.
    Zigzag,
    /// One colour with bands of another at the mouth, the equator and the
    /// crown.
    Banded,
    /// The rainbow, row by row.
    Rainbow,
    /// A navy crown with white stars over red and white gores.
    StarsAndStripes,
}

/// A modern hot-air balloon whose envelope is `r` metres in radius,
/// coloured by `rng`: as it is, and lit from inside by its burner (the
/// same mesh, its panels glowing after sunset).  The basket's floor is at
/// z = 0.  Also returns where the burner's flame shows.
pub(super) fn balloon(r: f64, rng: &mut fastrand::Rng) -> (MeshData, MeshData, DVec3) {
    let (pattern, colours) = design(rng);
    let equator = MOUTH_Z + DEPTH * r;
    // The envelope's height and radius `v` rows up from the mouth (0) to
    // the crown (ROWS).
    let profile = |v: f64| -> (f64, f64) {
        if v <= LOWER_ROWS as f64 {
            let u = v / LOWER_ROWS as f64;
            let x = MOUTH * r + (1.0 - MOUTH) * r * (u * PI / 2.0).sin().powf(0.7);
            (MOUTH_Z + DEPTH * r * u, x)
        } else {
            let a = (v - LOWER_ROWS as f64) / UPPER_ROWS as f64 * PI / 2.0;
            (equator + CROWN * r * a.sin(), r * a.cos())
        }
    };
    let point = |v: f64, u: f64| {
        let (z, x) = profile(v);
        let a = u / GORES as f64 * TAU;
        DVec3::new(x * a.cos(), x * a.sin(), z)
    };
    let mut quads: Vec<([DVec3; 4], usize)> = Vec::new();
    for row in 0..ROWS {
        for gore in 0..GORES {
            let k = colours[colour(pattern, colours.len(), row, gore)];
            for i in 0..SUB {
                for j in 0..SUB {
                    let v0 = row as f64 + j as f64 / SUB as f64;
                    let u0 = gore as f64 + i as f64 / SUB as f64;
                    let (v1, u1) = (v0 + 1.0 / SUB as f64, u0 + 1.0 / SUB as f64);
                    quads.push((
                        [point(v0, u0), point(v0, u1), point(v1, u1), point(v1, u0)],
                        k,
                    ));
                }
            }
        }
    }
    if pattern == Pattern::StarsAndStripes {
        stars(&mut quads, &point);
    }
    // The skirt: a short band down from the mouth in the first colour.
    for gore in 0..GORES {
        let at = |u: f64, z: f64| {
            let a = u / GORES as f64 * TAU;
            DVec3::new(MOUTH * r * a.cos(), MOUTH * r * a.sin(), z)
        };
        let (u0, u1) = (gore as f64, gore as f64 + 1.0);
        quads.push((
            [
                at(u0, MOUTH_Z - SKIRT),
                at(u1, MOUTH_Z - SKIRT),
                at(u1, MOUTH_Z),
                at(u0, MOUTH_Z),
            ],
            colours[0],
        ));
    }
    let envelope = |blink: fn(usize) -> f32| -> MeshData {
        // One mesh per colour, its shade a little different from the next
        // so the panels show as tones in the looks without colour.
        let mut panels: Vec<Mesh> = (0..COLOURS)
            .map(|k| Mesh::new(SHADE + 0.05 * (k % 3) as f64))
            .collect();
        for &(q, k) in &quads {
            panels[k].quad_blink(q, blink(k));
        }
        let mut out = MeshData::default();
        for m in panels {
            out.append(m.finish());
        }
        out
    };
    let mut plain = envelope(bright_blink);
    plain.append(rigging(r));
    let mut lit = envelope(glow_blink);
    lit.append(rigging(r));
    (plain, lit, DVec3::Z * (BASKET_HIGH + BURNER + 0.9))
}

/// The basket, the burner frame on four posts, and the cables from the
/// skirt of an envelope `r` metres in radius down to the frame.
fn rigging(r: f64) -> MeshData {
    let mut m = Mesh::new(SHADE);
    let b = BASKET / 2.0;
    let square = |half: f64, z: f64| {
        vec![
            DVec3::new(-half, -half, z),
            DVec3::new(half, -half, z),
            DVec3::new(half, half, z),
            DVec3::new(-half, half, z),
        ]
    };
    m.cap(&square(b, 0.0));
    m.rings(&[square(b, 0.0), square(b, BASKET_HIGH)]);
    let frame = BASKET_HIGH + BURNER;
    let top = square(b * 0.8, frame);
    for (low, high) in square(b * 0.9, BASKET_HIGH).iter().zip(&top) {
        m.wire(*low, *high, 0.06, 0.0);
    }
    for (a, c) in top.iter().zip(top.iter().cycle().skip(1)) {
        m.wire(*a, *c, 0.06, 0.0);
    }
    m.tube(
        DVec3::Z * (frame - 0.2),
        DVec3::Z * (frame + 0.25),
        0.25,
        8,
        false,
    );
    for i in 0..8 {
        let a = i as f64 / 8.0 * TAU;
        let rim = DVec3::new(a.cos() * MOUTH * r, a.sin() * MOUTH * r, MOUTH_Z - SKIRT);
        m.wire(rim, top[i / 2], 0.05, 0.0);
    }
    m.finish()
}

/// White five-pointed stars on every other panel of a row of the crown,
/// standing a little off the envelope.
fn stars(quads: &mut Vec<([DVec3; 4], usize)>, point: &impl Fn(f64, f64) -> DVec3) {
    let row = ROWS as f64 - 2.5;
    for gore in (0..GORES).step_by(2) {
        let u = gore as f64 + 0.5;
        let c = point(row, u);
        let out = DVec3::new(c.x, c.y, 0.0).normalize_or(DVec3::X);
        let across = (point(row, u + 0.1) - point(row, u - 0.1)).normalize_or(DVec3::Y);
        let up = (point(row + 0.1, u) - point(row - 0.1, u)).normalize_or(DVec3::Z);
        let size = c.distance(point(row, u + 0.5)) * 0.7;
        let centre = c + out * 0.08;
        let tip = |k: usize| {
            let a = PI / 2.0 + k as f64 * TAU / 10.0;
            let len = if k.is_multiple_of(2) {
                size
            } else {
                size * 0.4
            };
            centre + (across * a.cos() + up * a.sin()) * len
        };
        for k in 0..10 {
            quads.push(([centre, tip(k), tip(k + 1), centre], WHITE));
        }
    }
}

/// An envelope's design: its pattern and colours (indices into
/// [`COLOURS`]), the first also its skirt's.  Counts of colours that
/// repeat round the gores divide [`GORES`], so that no seam shows.
fn design(rng: &mut fastrand::Rng) -> (Pattern, Vec<usize>) {
    let mut vivid: Vec<usize> = (0..VIVID).collect();
    rng.shuffle(&mut vivid);
    let roll = rng.f64();
    if roll < 0.3 {
        let n = if rng.bool() { 4 } else { 8 };
        let step = if rng.bool() { 1 } else { n - 1 };
        (Pattern::Checks { step }, vivid[..n].to_vec())
    } else if roll < 0.4 {
        let other = if rng.bool() { BLACK } else { WHITE };
        (Pattern::Checkerboard, vec![vivid[0], other])
    } else if roll < 0.55 {
        let n = if rng.bool() { 2 } else { 4 };
        let mut c = vivid[..n].to_vec();
        if rng.f64() < 0.4 {
            c[n - 1] = WHITE;
        }
        (Pattern::Stripes, c)
    } else if roll < 0.7 {
        (Pattern::Zigzag, vivid[..3 + rng.usize(..2)].to_vec())
    } else if roll < 0.82 {
        (Pattern::Banded, vivid[..2].to_vec())
    } else if roll < 0.94 {
        (
            Pattern::Rainbow,
            vec![PURPLE, ROYAL, SKY, GREEN, YELLOW, ORANGE, RED],
        )
    } else {
        (Pattern::StarsAndStripes, vec![RED, WHITE, NAVY])
    }
}

/// Which of an envelope's `n` colours the panel `row` up (0 at the mouth)
/// and `gore` round takes.
fn colour(pattern: Pattern, n: usize, row: usize, gore: usize) -> usize {
    match pattern {
        Pattern::Checks { step } => (gore + step * row) % n,
        Pattern::Checkerboard => (gore + row) % 2,
        Pattern::Stripes => gore % n,
        Pattern::Zigzag => {
            let tooth = [0, 1, 2, 1][gore % 4];
            ((row + tooth) / 2) % n
        }
        Pattern::Banded => {
            let band = row == 0 || row + 1 == LOWER_ROWS || row == LOWER_ROWS || row + 1 == ROWS;
            usize::from(band)
        }
        Pattern::Rainbow => row * n / ROWS,
        Pattern::StarsAndStripes => {
            if row + 4 >= ROWS {
                2
            } else {
                gore % 2
            }
        }
    }
}

/// How strongly the burner of the balloon `index` burns at `time`, 0 to
/// 1: a burst of a few seconds every quarter to half minute, each balloon
/// at its own moments.
pub(super) fn burner(index: usize, time: f64) -> f64 {
    let period = 14.0 + 5.0 * (index % 4) as f64;
    let phase = (index as f64 * 0.618).fract();
    burst(index, (time / period + phase).fract() * period, time)
}

/// How strongly the burner of the balloon `index` burns at `time`, `t`
/// seconds into a burst, 0 to 1: the flame building up and dying away,
/// flickering as it roars; 0 outside the burst.
pub(super) fn burst(index: usize, t: f64, time: f64) -> f64 {
    if !(0.0..BURN + FLAME_DOWN).contains(&t) {
        return 0.0;
    }
    let flame = smooth(t / FLAME_UP) * (1.0 - smooth((t - BURN) / FLAME_DOWN));
    let roar = 0.5 + 0.25 * (time * 23.0 + index as f64).sin() + 0.25 * (time * 37.0).sin();
    flame * (1.0 - FLICKER * roar)
}

/// How long a burst lasts, flame dying away included, seconds.
pub(super) const BURST: f64 = BURN + FLAME_DOWN;

/// 0 below 0, 1 above 1, easing in and out between.
fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A radius for the next balloon's envelope.
pub(super) fn radius(rng: &mut fastrand::Rng) -> f64 {
    range(rng, RADIUS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paints(mesh: &MeshData) -> Vec<u32> {
        let mut paints: Vec<u32> = mesh
            .vertices
            .iter()
            .filter(|v| v.blink > 0.0)
            .map(|v| (v.blink * 255.0).round() as u32)
            .collect();
        paints.sort_unstable();
        paints.dedup();
        paints
    }

    #[test]
    fn a_balloon_hangs_its_basket_under_a_bright_envelope() {
        for seed in 0..40 {
            let mut rng = fastrand::Rng::with_seed(seed);
            let r = radius(&mut rng);
            let (plain, lit, burner) = balloon(r, &mut rng);
            let v = &plain.vertices;
            let low = v.iter().map(|v| v.pos[2]).fold(f32::MAX, f32::min);
            let high = v.iter().map(|v| v.pos[2]).fold(0.0, f32::max);
            assert!(low.abs() < 1e-3, "the basket's floor at 0: {low}");
            let top = MOUTH_Z + (DEPTH + CROWN) * r;
            assert!((f64::from(high) - top).abs() < 0.1, "crown at {high}");
            // The burner sits between the basket and the skirt.
            assert!(burner.z > BASKET_HIGH && burner.z < MOUTH_Z - SKIRT);
            // Two or more bright colours, and nothing else painted; the lit
            // envelope the same in the glowing codes.
            let (p, l) = (paints(&plain), paints(&lit));
            assert!(p.len() >= 2, "{p:?}");
            assert!(p.iter().all(|&k| (190..190 + COLOURS as u32).contains(&k)));
            let shifted: Vec<u32> = p.iter().map(|k| k + COLOURS as u32).collect();
            assert_eq!(shifted, l);
            assert_eq!(plain.vertices.len(), lit.vertices.len());
        }
    }

    #[test]
    fn neighbouring_checks_differ_all_the_way_round() {
        for n in [4, 8] {
            for step in [1, n - 1] {
                let p = Pattern::Checks { step };
                for row in 0..ROWS {
                    for gore in 0..GORES {
                        let c = colour(p, n, row, gore);
                        assert_ne!(c, colour(p, n, row, (gore + 1) % GORES));
                        if row + 1 < ROWS {
                            assert_ne!(c, colour(p, n, row + 1, gore));
                        }
                    }
                }
            }
        }
        // Stripes and checkerboards close up round the seam too.
        for n in [2, 4] {
            assert_ne!(
                colour(Pattern::Stripes, n, 0, GORES - 1),
                colour(Pattern::Stripes, n, 0, 0)
            );
        }
        assert_ne!(
            colour(Pattern::Checkerboard, 2, 3, GORES - 1),
            colour(Pattern::Checkerboard, 2, 3, 0)
        );
    }

    #[test]
    fn burners_fire_now_and_then_each_at_its_own_moments() {
        let on = |i: usize, t: f64| burner(i, t) > 0.1;
        for index in 0..5 {
            let lit = (0..600).filter(|&t| on(index, f64::from(t))).count();
            assert!((80..240).contains(&lit), "balloon {index}: {lit} s of 600");
        }
        let together = (0..600)
            .filter(|&t| (0..5).all(|i| on(i, f64::from(t))))
            .count();
        assert!(together < 30);
    }

    #[test]
    fn a_burner_flame_builds_up_and_dies_away() {
        // Never more than a small step from one frame to the next.
        for index in 0..5 {
            let mut last = burner(index, 0.0);
            for frame in 1..36_000 {
                let now = burner(index, f64::from(frame) / 60.0);
                assert!((0.0..=1.0).contains(&now));
                assert!(
                    (now - last).abs() < 0.12,
                    "balloon {index} at frame {frame}"
                );
                last = now;
            }
        }
    }
}
