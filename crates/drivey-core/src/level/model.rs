//! The modeller: a [`Level`] → polygons along its roads → extruded meshes.
//! Port of Drivey.js `lineModelers.js` + `modelLevel.js`.

use std::collections::HashMap;

use glam::{DVec2, DVec3};

use super::{
    Cityscape, Clouds, Feature, Item, Level, LevelError, Line, LineKind, Part, PartKind, Shape,
};
use crate::math::{fract, sanitize};
use crate::mesh::{MeshData, Paint, Shading, Star, StarKind, Strip, extrude, extrude_strips};
use crate::paths::{Polygon, circle, offset_points_t, offset_sample, square};
use crate::road::{Road, RoadSpec};

mod lights;

/// Everything a level turns into.
#[derive(Debug, Clone)]
pub struct Models {
    /// World geometry with alpha 1.
    pub opaque: MeshData,
    /// Rock made in code that keeps the level's own colour in the Cartoon
    /// look (the coast's cliff and headland), or Overpass's concrete
    /// structure, which takes concrete's; opaque.
    pub rock: MeshData,
    /// A river's surface, which the Cartoon look colours as water.
    pub water: MeshData,
    /// World geometry with alpha below 1, drawn after the opaque mesh.
    pub transparent: MeshData,
    /// Cloud discs, world-fixed, shown only from in-car cameras.
    pub clouds: MeshData,
    /// Stars (`<star>` parts): drawn as camera-facing points.
    pub stars: Vec<Star>,
    /// Holiday lights: bulbs along what the level picks to light (none on
    /// most levels), for the renderer to show in the season at night.
    pub lights: Vec<Star>,
    /// The built roads by id (the main road is `"mainRoad"`).
    pub roads: HashMap<String, Road>,
    /// Bounding-sphere radius of the opaque geometry (satellite camera
    /// height in Drivey.js).
    pub world_radius: f64,
}

impl Models {
    /// Add `scenery` built after the level: its meshes to the opaque
    /// geometry, each with an id of its own past every id in use, and
    /// its lamps to the stars.
    pub fn add_scenery(&mut self, scenery: crate::mesh::Scenery) {
        let first = [
            &self.opaque,
            &self.rock,
            &self.water,
            &self.transparent,
            &self.clouds,
        ]
        .iter()
        .flat_map(|m| m.vertices.iter().map(|v| v.id))
        .max()
        .unwrap_or(0)
            + 1;
        for (id, mut mesh) in (first..).zip(scenery.meshes) {
            mesh.set_id(id);
            self.opaque.append(mesh);
        }
        self.stars.extend(scenery.lanterns);
    }

    /// The main road.
    pub fn main_road(&self) -> &Road {
        self.roads
            .get(super::MAIN_ROAD)
            .expect("the modeller always builds mainRoad")
    }
}

/// Builds roads on demand, resolving `basis` chains.
struct Roads<'a> {
    specs: &'a HashMap<String, RoadSpec>,
    built: HashMap<String, Road>,
    clock_seed: u32,
}

impl Roads<'_> {
    fn get(&mut self, id: &str) -> Result<&Road, LevelError> {
        self.build(id, 0)?;
        Ok(&self.built[id])
    }

    /// A road built already (every road an item names is built before
    /// the items are modelled).
    fn road(&self, id: &str) -> Result<&Road, LevelError> {
        self.built
            .get(id)
            .ok_or_else(|| LevelError::UnknownRoad(id.to_string()))
    }

    fn build(&mut self, id: &str, depth: usize) -> Result<(), LevelError> {
        if self.built.contains_key(id) {
            return Ok(());
        }
        if depth > self.specs.len() {
            return Err(LevelError::RoadCycle(id.to_string()));
        }
        let spec = self
            .specs
            .get(id)
            .ok_or_else(|| LevelError::UnknownRoad(id.to_string()))?;
        let road = match &spec.basis {
            Some(basis) => {
                self.build(basis, depth + 1)?;
                spec.build(Some(&self.built[basis]), self.clock_seed)
            }
            None => spec.build(None, self.clock_seed),
        };
        tracing::debug!(id, length = road.length(), "built road");
        self.built.insert(id.to_string(), road);
        Ok(())
    }
}

/// A line's parameters as loop fractions (metres ÷ road length).
#[derive(Debug, Clone, Copy)]
struct LineParams {
    x: f64,
    width: f64,
    start: f64,
    end: f64,
    spacing: f64,
    length: f64,
}

/// The road's elevation at a loop fraction (0 on flat levels).
type Elevation<'a> = &'a (dyn Fn(f64) -> f64 + Sync);

/// Offset points lifted by the elevation at each point.
fn lifted(road: &Road, elevate: Elevation, offset: f64, p: &LineParams) -> Polygon {
    offset_points_t(road, offset, p.start, p.end, p.spacing)
        .into_iter()
        .map(|(pt, t)| pt.extend(elevate(t)))
        .collect()
}

fn model_solid(road: &Road, elevate: Elevation, p: LineParams) -> Vec<Polygon> {
    if p.start == p.end {
        return Vec::new();
    }
    let width = p.width.abs();
    let mut outside = lifted(road, elevate, p.x - width / 2.0, &p);
    let inside = lifted(road, elevate, p.x + width / 2.0, &p);
    outside.reverse();
    if (p.end - p.start).abs() < 1.0 {
        outside.extend(inside);
        vec![outside]
    } else {
        vec![outside, inside]
    }
}

/// A solid line as a [`Strip`]: both edges sampled at the union of the
/// points either would take, a ring when it spans the whole loop.
fn strip_solid(road: &Road, elevate: Elevation, p: LineParams) -> Option<Strip> {
    if p.start == p.end {
        return None;
    }
    let half = p.width.abs() / 2.0;
    let (a, b) = (p.x - half, p.x + half);
    let closed = (p.end - p.start).abs() >= 1.0;
    let mut ts: Vec<f64> = offset_points_t(road, a, p.start, p.end, p.spacing)
        .into_iter()
        .chain(offset_points_t(road, b, p.start, p.end, p.spacing))
        .map(|(_, t)| t)
        .collect();
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
    // Around the whole loop the last sample is the first one again.
    if closed
        && ts.len() > 1
        && let (Some(&first), Some(&last)) = (ts.first(), ts.last())
        && (last - first - 1.0).abs() < 1e-9
    {
        ts.pop();
    }
    let edge = |offset: f64| -> Vec<DVec3> {
        ts.iter()
            .map(|&t| offset_sample(road, t, offset).pos.extend(elevate(t)))
            .collect()
    };
    Some(Strip {
        left: edge(a),
        right: edge(b),
        closed,
    })
}

/// The loop-fraction ranges of a dashed line's dashes, as solid-line
/// parameters.
fn dash_params(p: LineParams) -> Vec<LineParams> {
    if p.start == p.end {
        return Vec::new();
    }
    let start = fract(p.start);
    let mut end = if p.end == 1.0 { 1.0 } else { fract(p.end) };
    if end < start {
        end += 1.0;
    }
    let dash_span = p.length + p.spacing;
    if dash_span <= 0.0 {
        return Vec::new();
    }
    let num_dashes = ((end - start) / dash_span).floor().max(0.0) as usize;
    (0..num_dashes)
        .map(|i| {
            let dash_start = start + i as f64 * dash_span;
            LineParams {
                start: dash_start,
                end: end.min(dash_start + p.length),
                spacing: 0.0,
                ..p
            }
        })
        .collect()
}

fn model_dashed(road: &Road, elevate: Elevation, p: LineParams) -> Vec<Polygon> {
    dash_params(p)
        .into_iter()
        .flat_map(|dash| model_solid(road, elevate, dash))
        .collect()
}

fn model_dotted(road: &Road, elevate: Elevation, p: LineParams) -> Vec<Polygon> {
    if p.start == p.end {
        return Vec::new();
    }
    offset_points_t(road, p.x, p.start, p.end, p.spacing)
        .into_iter()
        .map(|(pos, t)| {
            let z = elevate(t);
            circle(pos, p.width, true)
                .into_iter()
                .map(|q| q.with_z(z))
                .collect()
        })
        .collect()
}

/// A line as geometry: polygons for the tessellator (flat levels, as in
/// Drivey), or, with `strips` (a level whose road climbs and dives),
/// solid and dashed lines as [`Strip`]s.
#[derive(Debug, Default)]
struct LineGeometry {
    polygons: Vec<Polygon>,
    strips: Vec<Strip>,
}

fn model_line(
    kind: LineKind,
    road: &Road,
    elevate: Elevation,
    p: LineParams,
    strips: bool,
) -> LineGeometry {
    match (kind, strips) {
        (LineKind::Solid, true) => LineGeometry {
            strips: strip_solid(road, elevate, p).into_iter().collect(),
            ..Default::default()
        },
        (LineKind::Dashed, true) => LineGeometry {
            strips: dash_params(p)
                .into_iter()
                .filter_map(|dash| strip_solid(road, elevate, dash))
                .collect(),
            ..Default::default()
        },
        (LineKind::Solid, false) => LineGeometry {
            polygons: model_solid(road, elevate, p),
            ..Default::default()
        },
        (LineKind::Dashed, false) => LineGeometry {
            polygons: model_dashed(road, elevate, p),
            ..Default::default()
        },
        (LineKind::Dotted, _) => LineGeometry {
            polygons: model_dotted(road, elevate, p),
            ..Default::default()
        },
    }
}

fn part_kind_line(kind: PartKind) -> LineKind {
    match kind {
        PartKind::Box => LineKind::Dashed,
        PartKind::Disk | PartKind::Star | PartKind::BigStar | PartKind::NeutronStar => {
            LineKind::Dotted
        }
        PartKind::Wire => LineKind::Solid,
    }
}

/// A feature's stars: one every `spacing` along the road, at `x` (and
/// `-x` when mirrored), lifted by the elevation and the part's `y`.
fn model_stars(road: &Road, elevate: Elevation, part: &Part, p: LineParams) -> Vec<Star> {
    if p.start == p.end {
        return Vec::new();
    }
    let kind = match part.kind {
        PartKind::BigStar => StarKind::Big,
        PartKind::NeutronStar => StarKind::Neutron,
        _ => StarKind::Point,
    };
    let star = |(pos, t): (DVec2, f64)| Star {
        pos: [pos.x as f32, pos.y as f32, (elevate(t) + part.y) as f32],
        size: part.width.abs() as f32,
        shade: part.shade as f32,
        fade: part.fade as f32,
        alpha: part.alpha as f32,
        kind: kind as u8 as f32,
        angle: part.angle.to_radians() as f32,
        // Each star its own animation phase.
        seed: (fract(t * 7919.0) * 100.0) as f32,
        pad: [0.0; 2],
    };
    // Stars only at `start` plus whole spacings, short of `end`.  Drivey's
    // dotted rows also put one at the end of the range, which with a
    // start offset is the road's start, and over a whole loop is the
    // first one again: extra stars at the seam, or two in one place.
    let start = fract(p.start);
    let mut end = fract(p.end);
    if end <= start {
        end += 1.0;
    }
    let points = |x: f64| -> Vec<(DVec2, f64)> {
        if p.spacing <= 0.0 {
            let s = offset_sample(road, start, x);
            return vec![(s.pos, s.t)];
        }
        (0..)
            .map(|k| start + f64::from(k) * p.spacing)
            .take_while(|&t| t < end - 1e-9)
            .map(|t| {
                let s = offset_sample(road, t, x);
                (s.pos, s.t)
            })
            .collect()
    };
    let mut stars: Vec<Star> = points(p.x).into_iter().map(star).collect();
    if part.mirror {
        stars.extend(points(-p.x).into_iter().map(star));
    }
    stars
}

/// Polygon groups with their extrusion parameters, before placement.
struct Model {
    groups: Vec<Vec<Polygon>>,
    /// Bands triangulated pair by pair (see [`extrude_strips`]).
    strips: Vec<Strip>,
    height: f64,
    shading: Shading,
    y: f64,
    scale: DVec2,
}

impl Model {
    fn mesh(&self) -> MeshData {
        let mut mesh = extrude(&self.groups, self.height, self.shading);
        mesh.append(extrude_strips(&self.strips, self.height, self.shading));
        mesh.transform(DVec3::new(self.scale.x, self.scale.y, 1.0), self.y);
        mesh
    }

    fn is_transparent(&self) -> bool {
        self.shading.alpha < 1.0
    }
}

/// Whether `shape` is road paint: light, flat (no height) and made only of
/// narrow lines, like every level's lane markings.
fn is_paint(shape: &Shape) -> bool {
    shape.shade >= 0.5
        && shape.height == 0.0
        && !shape.lines.is_empty()
        && shape.lines.iter().all(|l| l.width <= 0.5)
}

/// Whether a paint line is the centre line (yellow): within a metre of
/// the road's middle.
fn is_centre(line: &Line) -> bool {
    line.x.abs() < 1.0
}

/// Whether feature `part` is a crossing's stripe: a light, flat, narrow
/// box (the zebra crossings).
fn is_crossing(part: &Part) -> bool {
    part.kind == PartKind::Box && part.height == 0.0 && part.shade >= 0.5 && part.width <= 0.6
}

/// A shape's models: one, or for road paint the centre line and the rest
/// apart, as they take different colours.
fn model_shape(
    shape: &Shape,
    roads: &Roads,
    elevate: Elevation,
    strips: bool,
) -> Result<Vec<Model>, LevelError> {
    if is_paint(shape) {
        let (centre, rest): (Vec<Line>, Vec<Line>) =
            shape.lines.iter().cloned().partition(is_centre);
        return [(centre, Paint::Yellow), (rest, Paint::White)]
            .into_iter()
            .filter(|(lines, _)| !lines.is_empty())
            .map(|(lines, paint)| model_lines(shape, &lines, Some(paint), roads, elevate, strips))
            .collect();
    }
    Ok(vec![model_lines(
        shape,
        &shape.lines,
        None,
        roads,
        elevate,
        strips,
    )?])
}

/// `lines` of `shape` as one model.
fn model_lines(
    shape: &Shape,
    lines: &[Line],
    paint: Option<Paint>,
    roads: &Roads,
    elevate: Elevation,
    strips: bool,
) -> Result<Model, LevelError> {
    let mut groups = Vec::new();
    let mut bands = Vec::new();
    for line in lines {
        let road = roads.road(&line.road)?;
        let road_length = road.length();
        let p = LineParams {
            x: line.x,
            width: line.width,
            start: sanitize(line.start.map_or(f64::NAN, |s| s / road_length), 0.0),
            end: sanitize(line.end.map_or(f64::NAN, |e| e / road_length), 1.0),
            spacing: line.spacing / road_length,
            length: line.length / road_length,
        };
        let mut add = |g: LineGeometry| {
            groups.push(g.polygons);
            bands.extend(g.strips);
        };
        add(model_line(line.kind, road, elevate, p, strips));
        if line.mirror {
            add(model_line(
                line.kind,
                road,
                elevate,
                LineParams { x: -line.x, ..p },
                strips,
            ));
        }
    }
    Ok(Model {
        groups,
        strips: bands,
        height: shape.height,
        shading: Shading {
            shade: shape.shade,
            alpha: shape.alpha,
            fade: shape.fade,
            paint,
        },
        y: shape.y,
        scale: shape.scale,
    })
}

fn model_feature(
    feature: &Feature,
    roads: &Roads,
    elevate: Elevation,
    strips: bool,
) -> Result<(Vec<Model>, Vec<Star>), LevelError> {
    let road = roads.road(&feature.road)?;
    let road_length = road.length();
    let start = sanitize(feature.start.map_or(f64::NAN, |s| s / road_length), 0.0);
    let end = sanitize(feature.end.map_or(f64::NAN, |e| e / road_length), 1.0);
    let spacing = feature.spacing / road_length;
    let mut models = Vec::new();
    let mut stars = Vec::new();
    for part in &feature.parts {
        let p = LineParams {
            x: part.x,
            width: part.width,
            start: start + part.z,
            end: end + part.z,
            spacing,
            length: part.length / road_length,
        };
        if matches!(
            part.kind,
            PartKind::Star | PartKind::BigStar | PartKind::NeutronStar
        ) {
            stars.extend(model_stars(road, elevate, part, p));
            continue;
        }
        let kind = part_kind_line(part.kind);
        let shading = Shading {
            shade: part.shade,
            alpha: part.alpha,
            fade: part.fade,
            paint: is_crossing(part).then_some(Paint::White),
        };
        let model = |g: LineGeometry| Model {
            groups: vec![g.polygons],
            strips: g.strips,
            height: part.height,
            shading,
            y: part.y,
            scale: DVec2::ONE,
        };
        models.push(model(model_line(kind, road, elevate, p, strips)));
        if part.mirror {
            models.push(model(model_line(
                kind,
                road,
                elevate,
                LineParams { x: -part.x, ..p },
                strips,
            )));
        }
    }
    Ok((models, stars))
}

/// An item's models and its stars, or `None` for items modelled in
/// order afterwards (cityscapes and clouds draw random numbers).
type Modelled = Option<Result<(Vec<Model>, Vec<Star>), LevelError>>;

/// Apply the features' `avoid` lists: each part whose centre lies inside
/// the outline of a shape it names is dropped.  `modelled` is the result
/// for each item, in order.
fn keep_out(items: &[Item], mut modelled: Vec<Modelled>) -> Vec<Modelled> {
    let wanted: Vec<&str> = items
        .iter()
        .filter_map(|item| match item {
            Item::Feature(f) => Some(f.avoid.iter().map(String::as_str)),
            _ => None,
        })
        .flatten()
        .collect();
    if wanted.is_empty() {
        return modelled;
    }
    // The named shapes' outlines in world space, as their models place them.
    let mut outlines: HashMap<&str, Vec<Vec<DVec2>>> = HashMap::new();
    for (item, result) in items.iter().zip(&modelled) {
        if let (Item::Shape(shape), Some(Ok((models, _)))) = (item, result)
            && let Some(id) = shape.id.as_deref().filter(|id| wanted.contains(id))
        {
            let polygons = outlines.entry(id).or_default();
            for model in models {
                for polygon in model.groups.iter().flatten() {
                    polygons.push(polygon.iter().map(|p| p.truncate() * model.scale).collect());
                }
            }
        }
    }
    for (item, result) in items.iter().zip(&mut modelled) {
        let (Item::Feature(feature), Some(Ok((models, _)))) = (item, result) else {
            continue;
        };
        let keep_out: Vec<&Vec<DVec2>> = feature
            .avoid
            .iter()
            .filter_map(|id| outlines.get(id.as_str()))
            .flatten()
            .collect();
        if keep_out.is_empty() {
            continue;
        }
        let mut dropped = 0;
        for model in models.iter_mut() {
            for group in &mut model.groups {
                let before = group.len();
                group.retain(|polygon| {
                    let centre = polygon.iter().map(|p| p.truncate()).sum::<DVec2>()
                        / polygon.len().max(1) as f64;
                    !keep_out.iter().any(|outline| inside(centre, outline))
                });
                dropped += before - group.len();
            }
        }
        tracing::debug!(avoid = ?feature.avoid, dropped, "feature parts kept out");
    }
    modelled
}

/// Whether `p` lies inside the polygon `outline` (even-odd rule).
fn inside(p: DVec2, outline: &[DVec2]) -> bool {
    let mut inside = false;
    let mut previous = outline.last().copied().unwrap_or_default();
    for &point in outline {
        if (point.y > p.y) != (previous.y > p.y)
            && p.x < (previous.x - point.x) * (p.y - point.y) / (previous.y - point.y) + point.x
        {
            inside = !inside;
        }
        previous = point;
    }
    inside
}

fn model_cityscape(
    city: &Cityscape,
    roads: &Roads,
    rng: &mut fastrand::Rng,
) -> Result<Vec<Model>, LevelError> {
    let road = roads.road(&city.road)?;
    let row_spacing = if city.row_spacing <= 0.0 {
        100.0
    } else {
        city.row_spacing
    };
    let column_spacing = if city.column_spacing <= 0.0 {
        100.0
    } else {
        city.column_spacing
    };
    let mut by_height: Vec<Vec<Polygon>> = vec![Vec::new(); city.heights.len()];
    if city.heights.is_empty() {
        return Ok(Vec::new());
    }
    let approximation = road.approximate(1000);
    let mut x = -city.radius;
    while x < city.radius {
        let mut y = -city.radius;
        while y < city.radius {
            let pos = DVec2::new(x, y);
            if pos.length() < city.radius {
                let nearest = road.point(approximation.nearest(pos));
                if nearest.distance(pos) > city.proximity {
                    let bucket = rng.usize(0..city.heights.len());
                    by_height[bucket].push(square(pos, city.width));
                }
            }
            y += column_spacing;
        }
        x += row_spacing;
    }
    // As Drivey.js: heights are filtered, then paired with buckets by the
    // filtered index.
    Ok(city
        .heights
        .iter()
        .filter(|&&h| h > 0.0)
        .enumerate()
        .map(|(index, &height)| Model {
            groups: by_height[index].iter().map(|sq| vec![sq.clone()]).collect(),
            strips: Vec::new(),
            height,
            shading: Shading {
                shade: city.shade,
                alpha: 1.0,
                fade: 0.0,
                paint: None,
            },
            y: 0.0,
            scale: DVec2::ONE,
        })
        .collect())
}

fn model_clouds(clouds: &Clouds, rng: &mut fastrand::Rng) -> Model {
    let groups = (0..clouds.count.max(0))
        .map(|_| {
            let r = rng.f64() * 0.6 + 0.3;
            let angle = rng.f64() * std::f64::consts::TAU;
            let pos = DVec2::new(r * angle.cos(), r * angle.sin()) * clouds.scale;
            vec![circle(pos, clouds.cloud_radius, true)]
        })
        .collect();
    Model {
        strips: Vec::new(),
        groups,
        height: 1.0,
        shading: Shading {
            shade: clouds.shade,
            alpha: 1.0,
            fade: 0.0,
            paint: None,
        },
        y: clouds.altitude,
        scale: DVec2::ONE,
    }
}

/// `items.iter().map(f).collect()` on all the cores, in order.  Thread
/// `k` takes the items whose index is `k` modulo the thread count
/// (interleaved: the heavy items tend to be neighbours, one feature's
/// repeats, so each thread gets its share) and returns them in order.
fn par_map<T: Sync, R: Send + Default>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    if threads < 2 || items.len() < 16 {
        return items.iter().map(f).collect();
    }
    let mut out: Vec<R> = (0..items.len()).map(|_| R::default()).collect();
    std::thread::scope(|scope| {
        let f = &f;
        let handles: Vec<_> = (0..threads)
            .map(|k| {
                scope.spawn(move || {
                    items
                        .iter()
                        .skip(k)
                        .step_by(threads)
                        .map(f)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for (k, handle) in handles.into_iter().enumerate() {
            // A panicking thread would take the whole level with it
            // (the error is logged by the panic hook); its share stays
            // empty rather than poisoning everything.
            let results = handle.join().unwrap_or_default();
            for (i, r) in results.into_iter().enumerate() {
                out[k + i * threads] = r;
            }
        }
    });
    out
}

/// Mesh every model on all the cores: the tessellation of a big level
/// is a good part of its modelling time, and the models are independent.
fn mesh_all(models: &[Model]) -> Vec<MeshData> {
    par_map(models, Model::mesh)
}

/// Model a level.  See [`Level::model`].
pub(super) fn model(level: &Level, seed: u64) -> Result<Models, LevelError> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let mut roads = Roads {
        specs: &level.roads,
        built: HashMap::new(),
        clock_seed: seed as u32,
    };
    roads.get(super::MAIN_ROAD)?;
    let elevate = |t: f64| level.elevation(t);
    // A road that climbs and dives needs its bands triangulated pair by
    // pair (see `extrude_strips`); flat levels keep Drivey's polygons.
    let strips = !level.profile.is_empty();

    // Build every road the items name first, so the items can be
    // modelled on all the cores (the Star Gate has 800 of them, sampled
    // along the road, and that is most of its modelling time).  Shapes
    // and features are independent; cityscapes and clouds draw random
    // numbers, so they are done in document order on this thread, and
    // the result is the same whatever the core count.
    let started = std::time::Instant::now();
    for item in &level.items {
        match item {
            Item::Shape(shape) => {
                for line in &shape.lines {
                    roads.get(&line.road)?;
                }
            }
            Item::Feature(feature) => {
                roads.get(&feature.road)?;
            }
            Item::Cityscape(city) => {
                roads.get(&city.road)?;
            }
            Item::Clouds(_) => {}
        }
    }
    let roads_ref = &roads;
    let parallel: Vec<Modelled> = par_map(&level.items, |item| match item {
        Item::Shape(shape) if crate::coast::replaces(level, shape) => None,
        Item::Shape(shape) => {
            Some(model_shape(shape, roads_ref, &elevate, strips).map(|m| (m, Vec::new())))
        }
        Item::Feature(feature) => Some(model_feature(feature, roads_ref, &elevate, strips)),
        Item::Cityscape(_) | Item::Clouds(_) => None,
    });
    let parallel = keep_out(&level.items, parallel);
    let mut models: Vec<Model> = Vec::new();
    // Whether each of `models` is a river's surface, or concrete.
    let mut wet: Vec<bool> = Vec::new();
    let mut stone: Vec<bool> = Vec::new();
    let mut stars: Vec<Star> = Vec::new();
    let mut cloud_models: Vec<Model> = Vec::new();
    let mut bulbs = lights::Bulbs::default();
    // The cityscape's towers, for the City's windows and rooftops, and the
    // cityscape itself, for its low-rise blocks.
    let mut towers: Vec<crate::city::Tower> = Vec::new();
    let mut cityscape: Option<&Cityscape> = None;
    for (item, modelled) in level.items.iter().zip(parallel) {
        match (item, modelled) {
            (_, Some(result)) => {
                let (m, s) = result?;
                lights::lights(level, item, &m, &mut bulbs);
                let river =
                    matches!(item, Item::Shape(shape) if crate::coast::is_water(level, shape));
                let concrete =
                    matches!(item, Item::Shape(shape) if crate::coast::is_concrete(level, shape));
                wet.resize(wet.len() + m.len(), river);
                stone.resize(stone.len() + m.len(), concrete);
                models.extend(m);
                stars.extend(s);
            }
            (Item::Cityscape(city), None) => {
                let m = model_cityscape(city, &roads, &mut rng)?;
                cityscape = Some(city);
                lights::lights(level, item, &m, &mut bulbs);
                for model in &m {
                    for polygon in model.groups.iter().flatten() {
                        let centre = polygon.iter().map(|p| p.truncate()).sum::<DVec2>()
                            / polygon.len().max(1) as f64;
                        towers.push(crate::city::Tower {
                            centre,
                            width: city.width,
                            height: model.height,
                        });
                    }
                }
                wet.resize(wet.len() + m.len(), false);
                stone.resize(stone.len() + m.len(), false);
                models.extend(m);
            }
            (Item::Clouds(c), None) => cloud_models.push(model_clouds(c, &mut rng)),
            (_, None) => {}
        }
    }
    let mut lights = bulbs.into_stars();
    let modelled_ms = started.elapsed().as_millis();
    let meshes = mesh_all(&models);
    let mut opaque = MeshData::default();
    let mut transparent = MeshData::default();
    let mut rock = MeshData::default();
    let mut water = MeshData::default();
    // One id per piece, as Drivey.js gives each geometry its own colour
    // for the blueprint look; 0 is the background.
    let mut ids = 1..;
    for (((model, mut mesh), river), concrete) in models.iter().zip(meshes).zip(wet).zip(stone) {
        mesh.set_id(ids.next().unwrap_or(0));
        if river {
            water.append(mesh);
        } else if concrete {
            rock.append(mesh);
        } else if model.is_transparent() {
            transparent.append(mesh);
        } else {
            opaque.append(mesh);
        }
    }
    if crate::west::runs_on(level) {
        let scenery = crate::west::scenery(roads.road(super::MAIN_ROAD)?, seed);
        for mut mesh in scenery.meshes {
            mesh.set_id(ids.next().unwrap_or(0));
            opaque.append(mesh);
        }
        stars.extend(scenery.lanterns);
    }
    if crate::city::runs_on(level) {
        let scenery = crate::city::scenery(&towers, seed);
        for mut mesh in scenery.meshes {
            mesh.set_id(ids.next().unwrap_or(0));
            opaque.append(mesh);
        }
        stars.extend(scenery.lanterns);
        if let Some(city) = cityscape {
            let road = roads.road(&city.road)?;
            for mut mesh in crate::city::blocks(city, road, &towers, seed).meshes {
                mesh.set_id(ids.next().unwrap_or(0));
                opaque.append(mesh);
            }
        }
    }
    if crate::coast::runs_on(level) {
        let scenery = crate::coast::scenery(roads.road(super::MAIN_ROAD)?, seed);
        for mut mesh in scenery.meshes {
            mesh.set_id(ids.next().unwrap_or(0));
            opaque.append(mesh);
        }
        stars.extend(scenery.lanterns);
        for mut mesh in scenery.rock {
            mesh.set_id(ids.next().unwrap_or(0));
            rock.append(mesh);
        }
        let mut bulbs = lights::Bulbs::default();
        for line in &scenery.garlands {
            bulbs.along(line, lights::GARLAND_SPACING, lights::GARLAND_SIZE);
        }
        lights.extend(bulbs.into_stars());
    }
    let mut clouds = MeshData::default();
    for mut mesh in mesh_all(&cloud_models) {
        mesh.set_id(ids.next().unwrap_or(0));
        clouds.append(mesh);
    }
    tracing::debug!(
        level = %level.name,
        modelled_ms,
        meshed_ms = started.elapsed().as_millis() - modelled_ms,
        models = models.len(),
        "modelling times"
    );
    let world_radius = opaque.bounding_radius();
    if crate::grid::runs_on(level) {
        // After the radius: the floor reaches far past the level itself.
        let floor = crate::grid::floor(&opaque);
        opaque.append(floor);
    }
    tracing::info!(
        level = %level.name,
        opaque = opaque.triangle_count(),
        transparent = transparent.triangle_count(),
        clouds = clouds.triangle_count(),
        stars = stars.len(),
        lights = lights.len(),
        world_radius,
        "modelled level"
    );
    Ok(Models {
        opaque,
        rock,
        water,
        transparent,
        clouds,
        stars,
        lights,
        roads: roads.built,
        world_radius,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex;

    #[test]
    fn lane_markings_are_paint() {
        let mut found = Vec::new();
        for b in crate::levels::BUILTIN {
            let level = crate::Level::parse(b.text).unwrap();
            for item in &level.items {
                if let Item::Shape(s) = item
                    && is_paint(s)
                {
                    found.push(format!("{}:{}", b.name, s.id.as_deref().unwrap_or("?")));
                }
            }
        }
        let found = found.join(" ");
        assert!(found.contains("IndustrialZone:whiteLines"), "{found}");
        assert!(found.contains("Overpass:roadLines"), "{found}");
        assert!(found.contains("City:roadLines"), "{found}");
        assert!(found.contains("CliffsideBeach:?"), "{found}");
        assert!(
            !found.contains("buildings") && !found.contains("tarmac"),
            "{found}"
        );
        assert!(!found.contains("TrainTracks"), "{found}");
    }

    #[test]
    fn centre_lines_are_yellow_and_crossings_white() {
        let level =
            crate::Level::parse(crate::levels::builtin("IndustrialZone").unwrap().text).unwrap();
        let models = level.model(7).unwrap();
        let count = |paint| {
            let blink = Paint::blink(Some(paint));
            models
                .opaque
                .vertices
                .iter()
                .filter(|v| v.blink == blink)
                .count()
        };
        assert!(count(Paint::Yellow) > 0 && count(Paint::White) > count(Paint::Yellow));
        let crossings = level.items.iter().find_map(|item| match item {
            Item::Feature(f) if f.parts.iter().any(is_crossing) => Some(f),
            _ => None,
        });
        assert!(crossings.is_some(), "no crossing stripes");
    }

    #[test]
    fn climbing_bands_have_no_long_triangles() {
        // A ring around a road that climbs and dives 30 m, and dashes on
        // it: before strips, the tessellator fanned vertices hundreds of
        // metres apart into tilted sheets.  Every triangle must stay
        // within a few sample steps (the sampler takes about 7 m).
        let level = level(
            r#"<drivey length="3000" windiness="0.5" profile="30, 5, 0">
                 <shape y="10" alpha="0.5"><solid width="12"></solid></shape>
                 <shape y="-10" alpha="0.5"><dashed width="1" length="200" spacing="50"></dashed></shape>
               </drivey>"#,
        );
        let models = level.model(7).unwrap();
        let tris = &models.transparent.vertices;
        assert!(!tris.is_empty());
        let longest = tris
            .chunks(3)
            .flat_map(|t| {
                let p = |v: &Vertex| DVec3::new(v.pos[0].into(), v.pos[1].into(), v.pos[2].into());
                [
                    p(&t[0]).distance(p(&t[1])),
                    p(&t[1]).distance(p(&t[2])),
                    p(&t[2]).distance(p(&t[0])),
                ]
            })
            .fold(0.0, f64::max);
        assert!(longest < 30.0, "a triangle edge {longest:.1} m long");
    }

    #[test]
    fn one_star_per_spot() {
        // One star a loop: one, not a pair on the same spot.
        let level = level(
            r#"<drivey length="1000"><feature spacing="1000" start="100"><big_star x="5"></big_star></feature>
               <feature spacing="250"><star x="-5"></star></feature></drivey>"#,
        );
        let models = level.model(1).unwrap();
        let big = models.stars.iter().filter(|s| s.kind == 1.0).count();
        let points = models.stars.iter().filter(|s| s.kind == 0.0).count();
        assert_eq!(big, 1);
        assert_eq!(points, 4);
    }

    fn level(text: &str) -> Level {
        Level::parse(text).unwrap()
    }

    #[test]
    fn dashes_count_and_lengths() {
        let lvl =
            level(r#"<drivey length="1000" spline-points="0,0, 100,0, 100,100, 0,100"></drivey>"#);
        let models = lvl.model(1).unwrap();
        let road = models.main_road();
        assert!((road.length() - 1000.0).abs() < 1e-6);
        let p = LineParams {
            x: 0.0,
            width: 0.2,
            start: 0.0,
            end: 1.0,
            spacing: 10.0 / 1000.0,
            length: 4.0 / 1000.0,
        };
        let flat = |_t: f64| 0.0;
        let dashes = model_dashed(road, &flat, p);
        assert_eq!(dashes.len(), 1000 / 14);
        // Each dash spans about 4 m along the road (its diagonal is
        // √(4² + 0.2²)).
        let first = &dashes[0];
        let diagonal = first
            .iter()
            .flat_map(|a| first.iter().map(move |b| a.distance(*b)))
            .fold(0.0, f64::max);
        assert!((diagonal - 4.005).abs() < 0.2, "{diagonal}");
        // A full-loop solid line is a ring of two polygons.
        let ring = model_solid(road, &flat, LineParams { spacing: 0.0, ..p });
        assert_eq!(ring.len(), 2);
        // A partial one is a single polygon.
        let band = model_solid(road, &flat, LineParams { end: 0.5, ..p });
        assert_eq!(band.len(), 1);
        // Dots: one disc per spacing plus the end.
        let dots = model_dotted(road, &flat, LineParams { spacing: 0.1, ..p });
        assert_eq!(dots.len(), 11);
    }

    #[test]
    fn features_keep_out_of_the_shapes_they_avoid() {
        // A post about every 10 m, and a 20 m wide block across the road
        // over one 40 m stretch: the posts inside it go, the others stay.
        let posts = |avoid: &str| {
            format!(
                r#"<drivey length="1000">
                <shape id="block" height="3"><dashed width="20" length="40" spacing="960"></dashed></shape>
                <feature spacing="10" {avoid}><box x="5" width="0.2" height="4" length="0.2"></box></feature>
                </drivey>"#
            )
        };
        let triangles = |text: &str| level(text).model(1).unwrap().opaque.triangle_count();
        let block_alone = triangles(
            r#"<drivey length="1000"><shape id="block" height="3"><dashed width="20" length="40" spacing="960"></dashed></shape></drivey>"#,
        );
        let all = triangles(&posts("")) - block_alone;
        let kept = triangles(&posts(r#"avoid="block""#)) - block_alone;
        // Boxes repeat every spacing + length (10.2 m): 98 on the loop.
        let per_post = all / 98;
        assert_eq!(all % 98, 0, "{all} triangles for 98 posts");
        // The block covers 40 m of the loop: four posts are in it.
        assert_eq!(kept / per_post, 94, "{} of 98 posts kept", kept / per_post);
        // An unknown id keeps everything.
        assert_eq!(triangles(&posts(r#"avoid="nothing""#)) - block_alone, all);
    }

    #[test]
    fn a_profile_lifts_the_geometry() {
        let lvl = level(
            r#"<drivey length="1000" profile="10, 1, 0"><shape height="1"><solid width="2"></solid></shape></drivey>"#,
        );
        let models = lvl.model(1).unwrap();
        let zs: Vec<f32> = models.opaque.vertices.iter().map(|v| v.pos[2]).collect();
        let (lo, hi) = zs
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &z| (lo.min(z), hi.max(z)));
        assert!(lo < -9.5 && hi > 10.5, "{lo} {hi}");
    }

    #[test]
    fn deep_dark_night_models() {
        let lvl = level(include_str!("../../../../levels/DeepDarkNight.html"));
        let models = lvl.model(7).unwrap();
        assert!(models.transparent.is_empty());
        assert!(models.clouds.is_empty());
        assert!(models.opaque.triangle_count() > 1000);
        // Posts every 50 m on a 7 km loop, both sides: 140 boxes, 12
        // triangles each, plus the lines.
        let posts = models
            .opaque
            .vertices
            .iter()
            .filter(|v| v.pos[2] > 0.5)
            .count();
        assert!(posts >= 140 * 4, "{posts}");
        assert!(
            models.world_radius > 500.0 && models.world_radius < 5000.0,
            "{}",
            models.world_radius
        );
        assert_eq!(lvl.model(7).unwrap().opaque, models.opaque);
        assert_ne!(lvl.model(8).unwrap().opaque, models.opaque);
    }

    #[test]
    fn transparency_cityscape_and_clouds_land_in_their_meshes() {
        let lvl = level(
            r#"<drivey length="1000">
                <shape alpha="0.5" height="2"><solid width="3"></solid></shape>
                <cityscape radius="600" row-spacing="200" column-spacing="200" heights="10, 0, 30" proximity="50"></cityscape>
                <clouds count="5" altitude="100"></clouds>
              </drivey>"#,
        );
        let models = lvl.model(3).unwrap();
        assert!(!models.transparent.is_empty());
        assert!(models.opaque.vertices.iter().all(|v| v.pos[2] <= 30.0));
        assert!(
            models
                .opaque
                .vertices
                .iter()
                .any(|v| v.pos[2] == 30.0 || v.pos[2] == 10.0)
        );
        assert_eq!(models.clouds.triangle_count() % 5, 0);
        assert!(models.clouds.vertices.iter().all(|v| v.pos[2] >= 100.0));
    }

    #[test]
    fn unknown_and_cyclic_roads_are_errors() {
        let lvl = level(r#"<drivey><shape><solid road="{mainRoad}"></solid></shape></drivey>"#);
        assert!(lvl.model(1).is_ok());
        let mut cyclic = lvl.clone();
        cyclic.roads.insert(
            "a".into(),
            RoadSpec {
                basis: Some("b".into()),
                ..RoadSpec::default()
            },
        );
        cyclic.roads.insert(
            "b".into(),
            RoadSpec {
                basis: Some("a".into()),
                ..RoadSpec::default()
            },
        );
        if let Item::Shape(s) = &mut cyclic.items[0] {
            s.lines[0].road = "a".into();
        }
        assert!(matches!(cyclic.model(1), Err(LevelError::RoadCycle(_))));
        if let Item::Shape(s) = &mut cyclic.items[0] {
            s.lines[0].road = "nope".into();
        }
        assert!(matches!(cyclic.model(1), Err(LevelError::UnknownRoad(_))));
    }

    #[test]
    fn all_twelve_levels_parse_and_model() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../levels");
        let mut count = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "html") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let lvl = Level::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let models = lvl
                .model(1)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(
                !models.opaque.is_empty() || !models.transparent.is_empty(),
                "{}: nothing modelled",
                path.display()
            );
            count += 1;
        }
        assert_eq!(count, 13);
    }
}
