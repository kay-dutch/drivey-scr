//! Mesh data for the silhouette renderer: extruded polygons with the
//! per-vertex shade, alpha, fade and bulge attributes of Drivey.js
//! `geometry.js`, and the sky dome of `Drivey.js: makeSky`.

use glam::DVec3;
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, FillVertexConstructor,
    VertexBuffers,
};

use crate::math::lerp;
use crate::paths::Polygon;

/// One vertex as the GPU sees it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// World position, z up.
    pub pos: [f32; 3],
    /// Shade 0..1 through the duotone ramp.
    pub shade: f32,
    /// Opacity.
    pub alpha: f32,
    /// Darkening per unit of screen depth over screen height.
    pub fade: f32,
    /// −1 for bottom vertices, +1 for top, 0 for none: the shader nudges
    /// them apart by about a pixel to hide cracks between caps and walls.
    pub bulge: f32,
    /// 0 for a steady shade; otherwise the number (in 255ths, from 1) of
    /// a cockpit light the shader lights up now and then (see
    /// [`crate::cockpit`]); the top values mark the sky ([`SKY_BLINK`])
    /// and road paint ([`Paint::blink`]).
    pub blink: f32,
    /// Which modelled piece this is (0 = none): the blueprint look outlines
    /// each piece where it meets another or the background.
    pub id: u32,
}

/// What a [`Star`] looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarKind {
    /// A soft round dot.
    Point = 0,
    /// A slightly darker disc under a very bright four-pointed star.
    Big = 1,
    /// A darker disc with two bright twisting jets from its poles.
    Neutron = 2,
    /// A holiday bulb: a warm white dot, twinkling.
    Bulb = 3,
    /// An oil lantern: a warm dot in a soft glow, flickering a little,
    /// lit after sunset in the Cartoon look.
    Lantern = 4,
    /// A steady lamp, white, red or green (see [`Star::lamp`]): a boat's
    /// navigation lights, lit after sunset in the Cartoon look.
    Lamp = 5,
}

/// A star: drawn by the shader as a sprite that always faces the camera
/// (Drivey has only extruded polygons, whose discs read as rectangles
/// seen edge-on).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Star {
    /// World position, z up.
    pub pos: [f32; 3],
    /// Diameter, metres: of the dot (points), of the four points' span
    /// (big stars), of the disc's sprite (neutron stars, whose jets
    /// reach four times as far each way).
    pub size: f32,
    /// Shade 0..1 through the duotone ramp.
    pub shade: f32,
    /// Darkening with distance, as on [`Vertex::fade`].
    pub fade: f32,
    /// Opacity at the centre.
    pub alpha: f32,
    /// [`StarKind`] as a number, for the shader.
    pub kind: f32,
    /// On-screen rotation, radians (the jets' direction, the points').
    pub angle: f32,
    /// A per-star number for the shader's animation phase.
    pub seed: f32,
    /// A bulb's colour (0 warm white, 1 red, 2 green, 3 yellow), then
    /// padding to 48 bytes.
    pub pad: [f32; 2],
}

impl Star {
    /// An oil lamp's light at `pos`, its glow `size` metres across (see
    /// [`StarKind::Lantern`]).
    pub fn lantern(pos: DVec3, size: f32) -> Star {
        let seed = (pos.x * 0.731 + pos.y * 1.177).rem_euclid(1.0) as f32 * 1000.0;
        Star {
            pos: pos.as_vec3().to_array(),
            size,
            shade: 1.0,
            fade: 0.0,
            alpha: 1.0,
            kind: StarKind::Lantern as u8 as f32,
            angle: 0.0,
            seed,
            pad: [0.0; 2],
        }
    }

    /// A steady lamp at `pos`, its glow `size` metres across, `colour` 0
    /// white, 1 red or 2 green (see [`StarKind::Lamp`]).
    pub fn lamp(pos: DVec3, size: f32, colour: u32) -> Star {
        Star {
            pos: pos.as_vec3().to_array(),
            size,
            shade: 1.0,
            fade: 0.0,
            alpha: 1.0,
            kind: StarKind::Lamp as u8 as f32,
            angle: 0.0,
            seed: 0.0,
            pad: [colour as f32, 0.0],
        }
    }

    /// A holiday bulb `size` metres across at `pos`, `colour` 0 warm
    /// white, 1 red, 2 green or 3 yellow (see [`StarKind::Bulb`]), its
    /// twinkle numbered by where it is.
    pub fn bulb(pos: DVec3, size: f32, colour: u32) -> Star {
        let seed = (pos.x * 12.9898 + pos.y * 78.233 + pos.z * 37.719).sin() * 43_758.545;
        Star {
            pos: pos.as_vec3().to_array(),
            size,
            shade: 1.0,
            fade: 0.0,
            alpha: 1.0,
            kind: StarKind::Bulb as u8 as f32,
            angle: 0.0,
            seed: (seed - seed.floor()) as f32 * 1000.0,
            pad: [colour as f32, 0.0],
        }
    }
}

/// Scenery made in code for one level: its pieces and its lights.
#[derive(Debug, Clone, Default)]
pub struct Scenery {
    /// Each piece its own mesh (the blueprint look outlines every piece).
    pub meshes: Vec<MeshData>,
    /// Its lamps, as [`StarKind::Lantern`] stars.
    pub lanterns: Vec<Star>,
    /// Lines to string holiday lights along, as the level's own items
    /// have them.
    pub garlands: Vec<Vec<glam::DVec3>>,
    /// Rock that keeps the level's own colour in the Cartoon look, each
    /// piece its own mesh.
    pub rock: Vec<MeshData>,
}

/// A triangle list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeshData {
    /// Three vertices per triangle.
    pub vertices: Vec<Vertex>,
}

impl MeshData {
    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.vertices.len() / 3
    }

    /// Whether there is nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }

    /// Mark every vertex as part of piece `id` (see [`Vertex::id`]).
    pub fn set_id(&mut self, id: u32) {
        for v in &mut self.vertices {
            v.id = id;
        }
    }

    /// Append another mesh.
    pub fn append(&mut self, other: MeshData) {
        self.vertices.extend(other.vertices);
    }

    /// Scale by `scale` then move up by `z`.
    pub fn transform(&mut self, scale: DVec3, z: f64) {
        for v in &mut self.vertices {
            v.pos = [
                (f64::from(v.pos[0]) * scale.x) as f32,
                (f64::from(v.pos[1]) * scale.y) as f32,
                (f64::from(v.pos[2]) * scale.z + z) as f32,
            ];
        }
    }

    /// Radius of the bounding sphere around the bounding box centre
    /// (three.js `computeBoundingSphere`).
    pub fn bounding_radius(&self) -> f64 {
        if self.vertices.is_empty() {
            return 0.0;
        }
        let mut min = DVec3::INFINITY;
        let mut max = DVec3::NEG_INFINITY;
        for v in &self.vertices {
            let p = DVec3::new(
                f64::from(v.pos[0]),
                f64::from(v.pos[1]),
                f64::from(v.pos[2]),
            );
            min = min.min(p);
            max = max.max(p);
        }
        let center = (min + max) * 0.5;
        self.vertices
            .iter()
            .map(|v| {
                DVec3::new(
                    f64::from(v.pos[0]),
                    f64::from(v.pos[1]),
                    f64::from(v.pos[2]),
                )
                .distance(center)
            })
            .fold(0.0, f64::max)
    }
}

/// Shade, alpha and fade shared by every vertex of an extrusion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shading {
    /// Shade 0..1.
    pub shade: f64,
    /// Opacity.
    pub alpha: f64,
    /// Distance fade.
    pub fade: f64,
    /// Road paint (lane markings, crossings), which the Cartoon look
    /// draws in its own colour by day.
    pub paint: Option<Paint>,
}

/// The colour of road paint by day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// Off-white: edge lines, lane lines, crossings.
    White,
    /// Yellow: the centre line.
    Yellow,
}

impl Paint {
    /// The [`Vertex::blink`] value that marks this paint rather than a
    /// cockpit light (whose numbers stay well under both).
    pub fn blink(paint: Option<Paint>) -> f32 {
        match paint {
            None => 0.0,
            Some(Paint::White) => 1.0,
            Some(Paint::Yellow) => 254.0 / 255.0,
        }
    }
}

/// Position plus the base height, interpolated by lyon where it has to
/// split edges.
struct Positions;

impl FillVertexConstructor<[f32; 3]> for Positions {
    fn new_vertex(&mut self, mut vertex: FillVertex) -> [f32; 3] {
        let p = vertex.position();
        let z = vertex
            .interpolated_attributes()
            .first()
            .copied()
            .unwrap_or(0.0);
        [p.x, p.y, z]
    }
}

/// Drop consecutive duplicates (and a last point equal to the first) that
/// closed offset loops produce.
fn cleaned(polygon: &Polygon) -> Vec<DVec3> {
    let mut out: Vec<DVec3> = Vec::with_capacity(polygon.len());
    for &p in polygon {
        if out
            .last()
            .is_none_or(|q| q.truncate().distance_squared(p.truncate()) > 1e-12)
        {
            out.push(p);
        }
    }
    while out.len() > 1
        && out[0]
            .truncate()
            .distance_squared(out[out.len() - 1].truncate())
            <= 1e-12
    {
        out.pop();
    }
    out
}

/// Triangulate a group of polygons together with the non-zero rule, so a
/// ring given as two loops of opposite winding comes out as a ring.
fn tessellate(group: &[Polygon]) -> Vec<[f32; 3]> {
    let mut builder = Path::builder_with_attributes(1);
    let mut any = false;
    for polygon in group {
        let pts = cleaned(polygon);
        if pts.len() < 3 {
            continue;
        }
        any = true;
        builder.begin(point(pts[0].x as f32, pts[0].y as f32), &[pts[0].z as f32]);
        for p in &pts[1..] {
            builder.line_to(point(p.x as f32, p.y as f32), &[p.z as f32]);
        }
        builder.end(true);
    }
    if !any {
        return Vec::new();
    }
    let path = builder.build();
    let mut buffers: VertexBuffers<[f32; 3], u32> = VertexBuffers::new();
    let options = FillOptions::tolerance(0.01).with_fill_rule(FillRule::NonZero);
    let mut tessellator = FillTessellator::new();
    if let Err(e) = tessellator.tessellate_path(
        &path,
        &options,
        &mut BuffersBuilder::new(&mut buffers, Positions),
    ) {
        tracing::warn!(error = %e, polygons = group.len(), "tessellation failed, group skipped");
        return Vec::new();
    }
    buffers
        .indices
        .iter()
        .map(|&i| buffers.vertices[i as usize])
        .collect()
}

/// Extrude polygon groups from each point's base height up by `depth`
/// (at least 1e-7, as Drivey.js): a top cap, a bottom cap and a wall quad
/// per edge.
pub fn extrude(groups: &[Vec<Polygon>], height: f64, shading: Shading) -> MeshData {
    let depth = height.abs().max(1e-7);
    let vertex = |x: f32, y: f32, z: f64, bulge: f32| Vertex {
        pos: [x, y, z as f32],
        shade: shading.shade as f32,
        alpha: shading.alpha as f32,
        fade: shading.fade as f32,
        bulge,
        blink: Paint::blink(shading.paint),
        id: 0,
    };
    let mut vertices = Vec::new();
    for group in groups {
        let cap = tessellate(group);
        vertices.extend(
            cap.iter()
                .map(|p| vertex(p[0], p[1], f64::from(p[2]) + depth, 1.0)),
        );
        vertices.extend(
            cap.iter()
                .map(|p| vertex(p[0], p[1], f64::from(p[2]), -1.0)),
        );
        for polygon in group {
            let pts = cleaned(polygon);
            if pts.len() < 2 {
                continue;
            }
            for (i, a) in pts.iter().enumerate() {
                let b = pts[(i + 1) % pts.len()];
                let (ax, ay, bx, by) = (a.x as f32, a.y as f32, b.x as f32, b.y as f32);
                vertices.extend([
                    vertex(ax, ay, a.z, -1.0),
                    vertex(bx, by, b.z, -1.0),
                    vertex(bx, by, b.z + depth, 1.0),
                    vertex(ax, ay, a.z, -1.0),
                    vertex(bx, by, b.z + depth, 1.0),
                    vertex(ax, ay, a.z + depth, 1.0),
                ]);
            }
        }
    }
    MeshData { vertices }
}

/// A band along a road given by its two edges sampled at the same points
/// (index `i` on one edge pairs with index `i` on the other), closed into
/// a ring or open at both ends.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    /// One edge, each point with its base height.
    pub left: Vec<DVec3>,
    /// The other edge, same length.
    pub right: Vec<DVec3>,
    /// Whether the last pair joins the first (a band around the loop).
    pub closed: bool,
}

/// Extrude strips like [`extrude`] does polygons: a top cap, a bottom
/// cap and walls along both edges (and across the ends of an open strip),
/// but triangulated pair by pair, so no triangle reaches further than one
/// sample step.  A general tessellator, which sees only the flat outline,
/// fans one vertex out to points hundreds of metres along the other edge;
/// on a road that climbs and dives those triangles become huge tilted
/// sheets.
pub fn extrude_strips(strips: &[Strip], height: f64, shading: Shading) -> MeshData {
    let depth = height.abs().max(1e-7);
    let vertex = |p: DVec3, up: bool| Vertex {
        pos: [
            p.x as f32,
            p.y as f32,
            (p.z + if up { depth } else { 0.0 }) as f32,
        ],
        shade: shading.shade as f32,
        alpha: shading.alpha as f32,
        fade: shading.fade as f32,
        bulge: if up { 1.0 } else { -1.0 },
        blink: Paint::blink(shading.paint),
        id: 0,
    };
    // Two triangles over a quad a-b-c-d (in order around it).
    let quad = |v: &mut Vec<Vertex>, a: Vertex, b: Vertex, c: Vertex, d: Vertex| {
        v.extend([a, b, c, a, c, d]);
    };
    let mut vertices = Vec::new();
    for strip in strips {
        let n = strip.left.len().min(strip.right.len());
        if n < 2 {
            continue;
        }
        let segments = if strip.closed { n } else { n - 1 };
        for i in 0..segments {
            let j = (i + 1) % n;
            let (l0, l1, r0, r1) = (strip.left[i], strip.left[j], strip.right[i], strip.right[j]);
            for up in [true, false] {
                quad(
                    &mut vertices,
                    vertex(l0, up),
                    vertex(l1, up),
                    vertex(r1, up),
                    vertex(r0, up),
                );
            }
            for (a, b) in [(l0, l1), (r0, r1)] {
                quad(
                    &mut vertices,
                    vertex(a, false),
                    vertex(b, false),
                    vertex(b, true),
                    vertex(a, true),
                );
            }
        }
        if !strip.closed {
            for i in [0, n - 1] {
                let (l, r) = (strip.left[i], strip.right[i]);
                quad(
                    &mut vertices,
                    vertex(l, false),
                    vertex(r, false),
                    vertex(r, true),
                    vertex(l, true),
                );
            }
        }
    }
    MeshData { vertices }
}

/// The [`Vertex::blink`] value that marks the sky dome, whose shade can
/// pass the light end without being a light (the shader keeps lights
/// white).
pub const SKY_BLINK: f32 = 253.0 / 255.0;

/// Radius of the sky dome (three.js: unit cylinder scaled by 100 000).
pub const SKY_RADIUS: f64 = 100_000.0;

/// The sky's shades (at the horizon, overhead) in the Cartoon look on
/// every open-sky level, whatever the level's own: the Industrial Zone's.
pub const CARTOON_SKY: (f64, f64) = (0.7, -0.15);

/// The sky: half a cylinder lying across the car's heading, arching
/// overhead, shaded from `sky_low` at the horizon to `sky_high` at the
/// zenith.  In car space: the car heads along +y, the dome's axis is x.
pub fn sky_dome(sky_low: f64, sky_high: f64) -> MeshData {
    const SEGMENTS: usize = 100;
    const HALF_LENGTH: f64 = 50.0 * SKY_RADIUS;
    let ring = |i: usize| {
        let theta = i as f64 / SEGMENTS as f64 * std::f64::consts::PI;
        let shade = lerp(sky_low, sky_high, theta.sin()) as f32;
        let y = (-theta.cos() * SKY_RADIUS) as f32;
        let z = (theta.sin() * SKY_RADIUS) as f32;
        let at = |x: f64| Vertex {
            pos: [x as f32, y, z],
            shade,
            alpha: 1.0,
            fade: 0.0,
            bulge: 0.0,
            blink: SKY_BLINK,
            id: 0,
        };
        (at(-HALF_LENGTH), at(HALF_LENGTH))
    };
    let mut vertices = Vec::with_capacity(SEGMENTS * 6);
    for i in 0..SEGMENTS {
        let (a0, a1) = ring(i);
        let (b0, b1) = ring(i + 1);
        vertices.extend([a0, a1, b1, a0, b1, b0]);
    }
    MeshData { vertices }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{circle, square};
    use glam::DVec2;

    const GREY: Shading = Shading {
        shade: 0.5,
        alpha: 1.0,
        fade: 0.0,
        paint: None,
    };

    #[test]
    fn a_square_extrudes_to_a_box() {
        let mesh = extrude(&[vec![square(DVec2::ZERO, 2.0)]], 3.0, GREY);
        // 2 triangles per cap, 2 per wall × 4 walls.
        assert_eq!(mesh.triangle_count(), 2 + 2 + 8);
        let zs: Vec<f32> = mesh.vertices.iter().map(|v| v.pos[2]).collect();
        assert!(zs.iter().all(|&z| z == 0.0 || z == 3.0));
        for v in &mesh.vertices {
            assert_eq!(v.bulge, if v.pos[2] > 0.0 { 1.0 } else { -1.0 });
            assert_eq!(v.shade, 0.5);
        }
        assert!((mesh.bounding_radius() - (1.0f64 + 1.0 + 2.25).sqrt()).abs() < 1e-6);
    }

    #[test]
    fn a_ring_of_two_loops_has_a_hole() {
        // Opposite windings, as the solid-line modeller produces them.
        let outer = circle(DVec2::ZERO, 10.0, true);
        let inner = circle(DVec2::ZERO, 8.0, false);
        let ring = extrude(&[vec![outer, inner]], 0.0, GREY);
        let top: Vec<&Vertex> = ring.vertices.iter().filter(|v| v.bulge > 0.0).collect();
        // No cap triangle vertex lies strictly inside the hole.
        for v in &top {
            let r = (f64::from(v.pos[0]).powi(2) + f64::from(v.pos[1]).powi(2)).sqrt();
            assert!(r > 7.9, "{r}");
        }
        // Cap area ≈ π(10² − 8²) = 113.
        let area: f64 = ring
            .vertices
            .chunks(3)
            .filter(|t| t[0].bulge > 0.0 && t[0].pos[2] > 0.0)
            .map(|t| {
                let (a, b, c) = (t[0].pos, t[1].pos, t[2].pos);
                0.5 * f64::from((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
            })
            .sum();
        assert!((area - 113.1).abs() < 3.0, "{area}");
    }

    #[test]
    fn base_heights_lift_caps_and_walls() {
        let mut sq = square(DVec2::ZERO, 2.0);
        for (i, p) in sq.iter_mut().enumerate() {
            p.z = i as f64;
        }
        let mesh = extrude(&[vec![sq]], 1.0, GREY);
        let zs: Vec<f32> = mesh.vertices.iter().map(|v| v.pos[2]).collect();
        assert!(zs.iter().cloned().fold(f32::MIN, f32::max) == 4.0);
        assert!(zs.iter().cloned().fold(f32::MAX, f32::min) == 0.0);
        // Top cap corners sit one above the base.
        let top = mesh
            .vertices
            .iter()
            .filter(|v| v.bulge > 0.0 && v.pos[0] == 1.0 && v.pos[1] == 1.0)
            .map(|v| v.pos[2])
            .next()
            .unwrap();
        assert_eq!(top, 3.0);
    }

    #[test]
    fn flat_shapes_still_get_both_caps_and_walls() {
        let mesh = extrude(&[vec![square(DVec2::ZERO, 1.0)]], 0.0, GREY);
        assert_eq!(mesh.triangle_count(), 12);
        assert!(mesh.vertices.iter().any(|v| v.bulge < 0.0));
        assert!(mesh.vertices.iter().any(|v| v.bulge > 0.0));
    }

    #[test]
    fn sky_dome_gradient() {
        let sky = sky_dome(0.7, -0.15);
        assert_eq!(sky.triangle_count(), 200);
        let horizon = sky.vertices.iter().filter(|v| v.pos[2].abs() < 1.0).count();
        assert!(horizon > 0);
        for v in &sky.vertices {
            let elevation = f64::from(v.pos[2]) / SKY_RADIUS;
            assert!((f64::from(v.shade) - lerp(0.7, -0.15, elevation)).abs() < 1e-3);
            assert!(v.pos[1].abs() <= SKY_RADIUS as f32 * 1.001);
        }
    }
}
