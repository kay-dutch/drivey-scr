//! Building blocks for scenery made in code: a road's centre line for
//! distances to it, and a mesh builder of one shade with tubes, swept
//! tubes, sagging wires and capped rings.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::mesh::{MeshData, Vertex};
use crate::road::Road;

/// The road's centre line sampled every few metres, for distances to it.
pub(crate) struct Line {
    points: Vec<DVec2>,
}

impl Line {
    /// Metres between samples.
    pub(crate) const STEP: f64 = 8.0;

    pub(crate) fn new(road: &Road) -> Line {
        Line::with_step(road, Self::STEP)
    }

    pub(crate) fn with_step(road: &Road, step: f64) -> Line {
        let n = (road.length() / step).ceil().max(8.0) as usize;
        Line {
            points: (0..n).map(|i| road.point(i as f64 / n as f64)).collect(),
        }
    }

    /// Metres from `p` to the nearest sample (within half a step of the
    /// true distance).
    pub(crate) fn distance(&self, p: DVec2) -> f64 {
        self.points
            .iter()
            .map(|q| q.distance_squared(p))
            .fold(f64::INFINITY, f64::min)
            .sqrt()
    }
}

/// Triangles of one shade.
pub(crate) struct Mesh {
    data: MeshData,
    shade: f32,
}

impl Mesh {
    pub(crate) fn new(shade: f64) -> Mesh {
        Mesh {
            data: MeshData::default(),
            shade: shade as f32,
        }
    }

    pub(crate) fn vertex(&self, p: DVec3, blink: f32) -> Vertex {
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

    pub(crate) fn tri(&mut self, a: DVec3, b: DVec3, c: DVec3) {
        self.tri_blink(a, b, c, 0.0);
    }

    pub(crate) fn tri_blink(&mut self, a: DVec3, b: DVec3, c: DVec3, blink: f32) {
        let v = [
            self.vertex(a, blink),
            self.vertex(b, blink),
            self.vertex(c, blink),
        ];
        self.data.vertices.extend(v);
    }

    pub(crate) fn quad_blink(&mut self, q: [DVec3; 4], blink: f32) {
        let v = q.map(|p| self.vertex(p, blink));
        self.data
            .vertices
            .extend([v[0], v[1], v[2], v[0], v[2], v[3]]);
    }

    pub(crate) fn quad(&mut self, q: [DVec3; 4]) {
        self.quad_blink(q, 0.0);
    }

    /// A fan over the closed outline `ring` from its centroid.
    pub(crate) fn cap(&mut self, ring: &[DVec3]) {
        let c = ring.iter().copied().sum::<DVec3>() / ring.len() as f64;
        for i in 0..ring.len() {
            self.tri(c, ring[i], ring[(i + 1) % ring.len()]);
        }
    }

    /// Bands between consecutive closed rings of the same length, capped
    /// at the top.
    pub(crate) fn rings(&mut self, rings: &[Vec<DVec3>]) {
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
    pub(crate) fn tube(&mut self, a: DVec3, b: DVec3, radius: f64, sides: usize, dome: bool) {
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
    pub(crate) fn wire(&mut self, a: DVec3, b: DVec3, thickness: f64, sag: f64) {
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
    pub(crate) fn sweep(&mut self, path: &[(DVec3, f64)], across: DVec3, sides: usize, dome: bool) {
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

    pub(crate) fn finish(self) -> MeshData {
        self.data
    }
}

/// A number drawn evenly between `lo` and `hi`.
pub(crate) fn range(rng: &mut fastrand::Rng, (lo, hi): (f64, f64)) -> f64 {
    lo + (hi - lo) * rng.f64()
}
