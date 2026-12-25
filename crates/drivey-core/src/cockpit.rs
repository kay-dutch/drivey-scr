//! The starship cockpit shown instead of the car dashboard on levels that
//! ask for it (`cockpit="true"`, the Star Gate), after the owner's
//! sketch: a dark silhouette in the level's palette.
//!
//! The dashboard is a smooth arch across the whole view that meets the
//! console at the top of its panel and curves down toward the screen's
//! sides, solid underneath like a real one, with a thin light strip along
//! its top edge and three long, solid panel strips on each side that
//! follow the curve.  The console in the middle, from the top: a small
//! cap; a panel widening downward with fifteen triangles laid out as in
//! the film (a row of nine, two groups of three on its ends) and a line
//! under them; and
//! a lower piece narrowing downward that runs off the bottom of the
//! screen.  The triangles are a slow kaleidoscope: each fades in, glows
//! a low amber for 16 to 30 seconds, fades out and rests, on its own
//! cycle, so about two thirds glow at any moment (`Vertex::blink`, timed
//! by the shader).  No wheel, no stick, nothing else moves: it is meant
//! to be calm.
//!
//! Coordinates are in units of half the screen height: `y` from -1
//! (bottom edge) to 1 (top edge), `x` the same scale with 0 the centre,
//! so the cockpit keeps its shape on any screen.  `z` stacks the layers
//! a hair apart toward the camera.  The renderer places the mesh in
//! camera space at a distance where these units match the screen.

use crate::mesh::{MeshData, Vertex};

/// Shades through the level's duotone ramp.
const BODY: f32 = 0.05;
const EDGE: f32 = 0.16;
const PANEL: f32 = 0.11;
const STRIP: f32 = 0.58;

/// How many triangle lights the console has (each numbered for the
/// shader, which gives each its own cycle).
pub const TRIANGLES: usize = 15;

/// Shade of a triangle that is off: dark, but just visible.
const OFF: f32 = 0.14;

/// The triangles' squash for the panel's backward tilt, and how far each
/// is shrunk inside its slot.
const SQUASH: f32 = 0.75;
const INSET: f32 = 0.72;

/// Horizontal run per unit of height of a triangle's slanted side (an
/// equilateral triangle squashed by `SQUASH`); the panel's sides follow
/// it.
const SLOPE: f32 = 0.5 / (0.866_025_4 * SQUASH);

/// Depth step between layers (in camera units once placed; tiny next to
/// anything else in the scene).
const LAYER: f32 = 0.02;

/// Layers, back to front.
const DASHBOARD: u8 = 0;
const DASHBOARD_DETAIL: u8 = 1;
const CONSOLE: u8 = 2;
const CONSOLE_DETAIL: u8 = 3;

struct Builder {
    vertices: Vec<Vertex>,
}

impl Builder {
    /// A convex polygon, fanned from its first point.
    fn poly(&mut self, points: &[(f32, f32)], shade: f32, layer: u8, blink: f32) {
        let z = f32::from(layer) * LAYER;
        let v = |(x, y): (f32, f32)| Vertex {
            pos: [x, y, z],
            shade,
            alpha: 1.0,
            fade: 0.0,
            bulge: 0.0,
            blink,
            id: 0,
        };
        for i in 1..points.len().saturating_sub(1) {
            self.vertices
                .extend([v(points[0]), v(points[i]), v(points[i + 1])]);
        }
    }

    /// Thin lines along a path, closed or not.
    fn lines(&mut self, points: &[(f32, f32)], closed: bool, shade: f32, layer: u8) {
        const WIDTH: f32 = 0.006;
        let n = points.len();
        let segments = if closed { n } else { n.saturating_sub(1) };
        for i in 0..segments {
            let (ax, ay) = points[i];
            let (bx, by) = points[(i + 1) % n];
            let (dx, dy) = (bx - ax, by - ay);
            let len = (dx * dx + dy * dy).sqrt().max(1e-6);
            let (nx, ny) = (-dy / len * WIDTH / 2.0, dx / len * WIDTH / 2.0);
            self.poly(
                &[
                    (ax - nx, ay - ny),
                    (bx - nx, by - ny),
                    (bx + nx, by + ny),
                    (ax + nx, ay + ny),
                ],
                shade,
                layer,
                0.0,
            );
        }
    }
}

/// The `Vertex::blink` value of triangle light `n` (0-based): its number
/// plus one, in 255ths, as the vertex format stores it in a byte.
fn light(n: usize) -> f32 {
    (n + 1) as f32 / 255.0
}

/// Height of the dashboard's top edge at `x`: meets the console at its
/// panel's top and curves down toward the sides (to about the console's
/// lower piece at the sides of a 16:9 screen), levelled off further out
/// for very wide screens.
fn arch(x: f32) -> f32 {
    (-0.585 - 0.085 * x * x).max(-0.95)
}

/// The dashboard: the arch, solid underneath, its light strip, and three
/// long panel strips on each side following the curve.  It reaches three
/// half-heights out each way, wider than any screen.
fn dashboard(b: &mut Builder) {
    const REACH: f32 = 3.0;
    const STEPS: usize = 80;
    let xs: Vec<f32> = (0..=STEPS)
        .map(|i| -REACH + 2.0 * REACH * i as f32 / STEPS as f32)
        .collect();

    // The body, in vertical slices (levelled off at the ends the region
    // is no longer convex).
    for pair in xs.windows(2) {
        let (x0, x1) = (pair[0], pair[1]);
        b.poly(
            &[(x0, -1.05), (x1, -1.05), (x1, arch(x1)), (x0, arch(x0))],
            BODY,
            DASHBOARD,
            0.0,
        );
    }

    // The light strip along the top edge.
    const STRIP_WIDTH: f32 = 0.012;
    for pair in xs.windows(2) {
        let (x0, x1) = (pair[0], pair[1]);
        b.poly(
            &[
                (x0, arch(x0) - STRIP_WIDTH),
                (x1, arch(x1) - STRIP_WIDTH),
                (x1, arch(x1)),
                (x0, arch(x0)),
            ],
            STRIP,
            DASHBOARD_DETAIL,
            0.0,
        );
    }

    // Three long, solid panel strips on each side, following the curve
    // below the edge, each starting a little further out.
    for side in [-1.0f32, 1.0] {
        for (row, (from, to)) in [(0.40, 1.15), (0.48, 1.35), (0.58, 1.55)]
            .into_iter()
            .enumerate()
        {
            let depth = 0.07 + row as f32 * 0.06;
            let steps = 16;
            let at = |i: usize| from + (to - from) * i as f32 / steps as f32;
            for i in 0..steps {
                let (x0, x1) = (at(i), at(i + 1));
                let (y0, y1) = (arch(side * x0) - depth, arch(side * x1) - depth);
                b.poly(
                    &[
                        (side * x0, y0 - 0.022),
                        (side * x1, y1 - 0.022),
                        (side * x1, y1),
                        (side * x0, y0),
                    ],
                    PANEL,
                    DASHBOARD_DETAIL,
                    0.0,
                );
            }
        }
    }
}

/// The console: cap, triangle panel, lower piece.
fn console(b: &mut Builder) {
    // The lower piece, narrowing downward and running off the bottom of
    // the screen (no bottom line, per the sketch).
    let lower = [
        (-0.35, -0.845),
        (0.35, -0.845),
        (0.14, -0.94),
        (0.14, -1.05),
        (-0.14, -1.05),
        (-0.14, -0.94),
    ];
    b.poly(&lower, BODY, CONSOLE, 0.0);
    b.lines(
        &[(0.14, -1.05), (0.14, -0.94), (0.35, -0.845)],
        false,
        EDGE,
        CONSOLE_DETAIL,
    );
    b.lines(
        &[
            (-0.14, -1.05),
            (-0.14, -0.94),
            (-0.35, -0.845),
            (0.35, -0.845),
        ],
        false,
        EDGE,
        CONSOLE_DETAIL,
    );

    // The panel, widening downward.
    let (top, bottom) = (-0.60, -0.83);
    let half_top = 0.18;
    // Its sides run parallel to the triangles' slanted sides, as in the
    // film's panel.
    let half_bottom = half_top + (top - bottom) * SLOPE;
    let panel = [
        (-half_bottom, bottom),
        (half_bottom, bottom),
        (half_top, top),
        (-half_top, top),
    ];
    b.poly(&panel, BODY, CONSOLE, 0.0);
    b.lines(&panel, true, EDGE, CONSOLE_DETAIL);

    // The fifteen triangles, as in the film's panel: a row of nine
    // (five pointing up, four down) and, on it, two groups of three (up,
    // down, up) at its ends, each group's outer edge continuing the
    // row's slanted side line, with a gap between the groups.  They are
    // equilateral on the panel; the panel leans back, so they are drawn
    // squashed to three quarters of their height.
    let band_bottom = -0.80;
    let half_at = |y: f32| half_top + (half_bottom - half_top) * (top - y) / (top - bottom);
    let side = 0.12;
    let height = side * 3f32.sqrt() / 2.0 * SQUASH;
    // (centre x in sides, row, points up)
    let mut cells: Vec<(f32, f32, bool)> = Vec::with_capacity(TRIANGLES);
    for k in 0..9 {
        cells.push((-2.0 + k as f32 * 0.5, 0.0, k % 2 == 0));
    }
    for group in [-1.0f32, 1.0] {
        for (dx, up) in [(-0.5, true), (0.0, false), (0.5, true)] {
            cells.push((group + dx, 1.0, up));
        }
    }
    for (i, &(cx, row, up)) in cells.iter().enumerate() {
        let x = cx * side;
        let y0 = band_bottom + row * height;
        let y1 = y0 + height;
        let points = if up {
            [(x - side / 2.0, y0), (x + side / 2.0, y0), (x, y1)]
        } else {
            [(x - side / 2.0, y1), (x + side / 2.0, y1), (x, y0)]
        };
        // Shrunk toward its centre, so the dark panel shows between the
        // triangles as even channels, as in the film (tiled, they would
        // read as one solid shape).
        let (gx, gy) = (
            points.iter().map(|p| p.0).sum::<f32>() / 3.0,
            points.iter().map(|p| p.1).sum::<f32>() / 3.0,
        );
        let inset = points.map(|(x, y)| (gx + (x - gx) * INSET, gy + (y - gy) * INSET));
        b.poly(&inset, OFF, CONSOLE_DETAIL, light(i));
    }
    let half_line = half_at(band_bottom) - 0.02;
    b.lines(
        &[
            (-half_line, band_bottom - 0.012),
            (half_line, band_bottom - 0.012),
        ],
        false,
        EDGE,
        CONSOLE_DETAIL,
    );

    // The cap.
    let cap = [
        (-0.15, top),
        (0.15, top),
        (0.15, top + 0.04),
        (-0.15, top + 0.04),
    ];
    b.poly(&cap, BODY, CONSOLE, 0.0);
    b.lines(&cap, true, EDGE, CONSOLE_DETAIL);
}

/// The cockpit's mesh.
pub fn cockpit() -> MeshData {
    let mut b = Builder {
        vertices: Vec::new(),
    };
    dashboard(&mut b);
    console(&mut b);
    MeshData {
        vertices: b.vertices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_low_and_has_fifteen_lights() {
        let mesh = cockpit();
        assert!(!mesh.is_empty());
        for v in &mesh.vertices {
            // The bottom quarter of the screen; the dashboard reaches past
            // any screen's sides.
            assert!(v.pos[1] <= -0.55 && v.pos[1] >= -1.06, "y {}", v.pos[1]);
            assert!(v.pos[0].abs() <= 3.0 + 1e-4, "x {}", v.pos[0]);
        }
        // Exactly TRIANGLES numbered lights, one triangle each.
        let mut numbers: Vec<u32> = mesh
            .vertices
            .iter()
            .filter(|v| v.blink > 0.0)
            .map(|v| (v.blink * 255.0).round() as u32)
            .collect();
        assert_eq!(numbers.len(), 3 * TRIANGLES);
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(numbers, (1..=TRIANGLES as u32).collect::<Vec<_>>());
        // Clear of the number that marks road paint.
        assert!(light(TRIANGLES - 1) < crate::mesh::Paint::blink(Some(crate::mesh::Paint::Yellow)));
    }

    #[test]
    fn the_triangles_fit_the_panel() {
        // Each triangle lies within the panel's slanted sides.
        let mesh = cockpit();
        for v in mesh.vertices.iter().filter(|v| v.blink > 0.0) {
            let (x, y) = (v.pos[0], v.pos[1]);
            let half = 0.18 + (-0.60 - y) * SLOPE;
            assert!(x.abs() < half, "({x}, {y}) outside the panel");
        }
    }
}
