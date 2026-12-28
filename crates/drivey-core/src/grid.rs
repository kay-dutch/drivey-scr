//! The Central Systems Matrix's floor: a flat plane just under the road,
//! reaching far past the level on every side. Its glowing grid lines are
//! drawn by the shader from the world position (blink [`GRID_BLINK`]), in
//! the Cartoon look only; in the others the shader leaves it out.

use crate::level::Level;
use crate::mesh::{MeshData, Vertex};

/// The blink value that marks the floor for the shader.
pub const GRID_BLINK: f32 = 220.0 / 255.0;

/// Metres of floor beyond the level's furthest piece: far enough that its
/// edge is under a pixel below the horizon from the driver's height.
const MARGIN: f64 = 2500.0;

/// The floor's tile size, metres. Tiles rather than one quad keep each
/// triangle small enough for the vertex stage's per-vertex work.
const TILE: f64 = 100.0;

/// The floor's height: a little under the road, so the road covers it.
const FLOOR_Z: f32 = -0.03;

/// Whether `level` gets the grid floor.
pub fn runs_on(level: &Level) -> bool {
    level.name == "Central Systems Matrix"
}

/// The floor under everything in `world`, out to [`MARGIN`] past it.
pub fn floor(world: &MeshData) -> MeshData {
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for v in &world.vertices {
        for k in 0..2 {
            min[k] = min[k].min(f64::from(v.pos[k]));
            max[k] = max[k].max(f64::from(v.pos[k]));
        }
    }
    if min[0] > max[0] {
        (min, max) = ([0.0; 2], [0.0; 2]);
    }
    // Whole tiles, aligned to the tile grid.
    let start = |k: usize| ((min[k] - MARGIN) / TILE).floor() * TILE;
    let count = |k: usize| (((max[k] + MARGIN) - start(k)) / TILE).ceil().max(1.0) as usize;
    let (x0, y0, nx, ny) = (start(0), start(1), count(0), count(1));
    let at = |x: f64, y: f64| Vertex {
        pos: [x as f32, y as f32, FLOOR_Z],
        shade: 0.0,
        alpha: 1.0,
        fade: 0.0,
        bulge: 0.0,
        blink: GRID_BLINK,
        id: 0,
    };
    let mut vertices = Vec::with_capacity(nx * ny * 6);
    for i in 0..nx {
        for j in 0..ny {
            let (xa, ya) = (x0 + i as f64 * TILE, y0 + j as f64 * TILE);
            let (xb, yb) = (xa + TILE, ya + TILE);
            vertices.extend([
                at(xa, ya),
                at(xb, ya),
                at(xb, yb),
                at(xa, ya),
                at(xb, yb),
                at(xa, yb),
            ]);
        }
    }
    MeshData { vertices }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(half: f32) -> MeshData {
        let v = |x: f32, y: f32| Vertex {
            pos: [x, y, 0.0],
            shade: 0.5,
            alpha: 1.0,
            fade: 0.0,
            bulge: 0.0,
            blink: 0.0,
            id: 1,
        };
        MeshData {
            vertices: vec![v(-half, -half), v(half, -half), v(half, half)],
        }
    }

    #[test]
    fn floor_reaches_past_the_world_under_the_road() {
        let floor = floor(&square(300.0));
        assert!(!floor.is_empty());
        let reach = 300.0 + MARGIN as f32;
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for v in &floor.vertices {
            assert_eq!(v.pos[2], FLOOR_Z);
            assert!(v.pos[2] < 0.0);
            assert_eq!(v.blink, GRID_BLINK);
            lo = lo.min(v.pos[0].min(v.pos[1]));
            hi = hi.max(v.pos[0].max(v.pos[1]));
        }
        assert!(lo <= -reach && hi >= reach, "{lo} {hi}");
        assert!(hi < reach + 2.0 * TILE as f32);
        // Upward faces: counter-clockwise seen from above.
        for t in floor.vertices.chunks(3) {
            let (a, b, c) = (t[0].pos, t[1].pos, t[2].pos);
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(cross > 0.0);
        }
    }

    #[test]
    fn an_empty_world_still_gets_a_floor() {
        assert!(!floor(&MeshData::default()).is_empty());
    }

    #[test]
    fn only_spectre_has_it() {
        for b in crate::levels::BUILTIN {
            let level = Level::builtin(b.name).expect("built in").expect("parses");
            assert_eq!(runs_on(&level), b.name == "Spectre", "{}", b.name);
        }
    }
}
