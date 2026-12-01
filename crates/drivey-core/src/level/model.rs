//! The modeller: a [`Level`] → polygons along its roads → extruded meshes.
//! Port of Drivey.js `lineModelers.js` + `modelLevel.js`.

use std::collections::HashMap;

use glam::{DVec2, DVec3};

use super::{Cityscape, Clouds, Feature, Item, Level, LevelError, LineKind, PartKind, Shape};
use crate::math::{fract, sanitize};
use crate::mesh::{MeshData, Shading, extrude};
use crate::paths::{Polygon, circle, offset_points_t, square};
use crate::road::{Road, RoadSpec};

/// Everything a level turns into.
#[derive(Debug, Clone)]
pub struct Models {
    /// World geometry with alpha 1.
    pub opaque: MeshData,
    /// World geometry with alpha below 1, drawn after the opaque mesh.
    pub transparent: MeshData,
    /// Cloud discs, world-fixed, shown only from in-car cameras.
    pub clouds: MeshData,
    /// The built roads by id (the main road is `"mainRoad"`).
    pub roads: HashMap<String, Road>,
    /// Bounding-sphere radius of the opaque geometry (satellite camera
    /// height in Drivey.js).
    pub world_radius: f64,
}

impl Models {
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

fn model_dashed(road: &Road, elevate: Elevation, p: LineParams) -> Vec<Polygon> {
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
        .flat_map(|i| {
            let dash_start = start + i as f64 * dash_span;
            model_solid(
                road,
                elevate,
                LineParams {
                    start: dash_start,
                    end: end.min(dash_start + p.length),
                    spacing: 0.0,
                    ..p
                },
            )
        })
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

fn model_line(kind: LineKind, road: &Road, elevate: Elevation, p: LineParams) -> Vec<Polygon> {
    match kind {
        LineKind::Solid => model_solid(road, elevate, p),
        LineKind::Dashed => model_dashed(road, elevate, p),
        LineKind::Dotted => model_dotted(road, elevate, p),
    }
}

fn part_kind_line(kind: PartKind) -> LineKind {
    match kind {
        PartKind::Box => LineKind::Dashed,
        PartKind::Disk => LineKind::Dotted,
        PartKind::Wire => LineKind::Solid,
    }
}

/// Polygon groups with their extrusion parameters, before placement.
struct Model {
    groups: Vec<Vec<Polygon>>,
    height: f64,
    shading: Shading,
    y: f64,
    scale: DVec2,
}

impl Model {
    fn mesh(&self) -> MeshData {
        let mut mesh = extrude(&self.groups, self.height, self.shading);
        mesh.transform(DVec3::new(self.scale.x, self.scale.y, 1.0), self.y);
        mesh
    }

    fn is_transparent(&self) -> bool {
        self.shading.alpha < 1.0
    }
}

fn model_shape(shape: &Shape, roads: &Roads, elevate: Elevation) -> Result<Model, LevelError> {
    let mut groups = Vec::new();
    for line in &shape.lines {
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
        groups.push(model_line(line.kind, road, elevate, p));
        if line.mirror {
            groups.push(model_line(
                line.kind,
                road,
                elevate,
                LineParams { x: -line.x, ..p },
            ));
        }
    }
    Ok(Model {
        groups,
        height: shape.height,
        shading: Shading {
            shade: shape.shade,
            alpha: shape.alpha,
            fade: shape.fade,
        },
        y: shape.y,
        scale: shape.scale,
    })
}

fn model_feature(
    feature: &Feature,
    roads: &Roads,
    elevate: Elevation,
) -> Result<Vec<Model>, LevelError> {
    let road = roads.road(&feature.road)?;
    let road_length = road.length();
    let start = sanitize(feature.start.map_or(f64::NAN, |s| s / road_length), 0.0);
    let end = sanitize(feature.end.map_or(f64::NAN, |e| e / road_length), 1.0);
    let spacing = feature.spacing / road_length;
    let mut models = Vec::new();
    for part in &feature.parts {
        let p = LineParams {
            x: part.x,
            width: part.width,
            start: start + part.z,
            end: end + part.z,
            spacing,
            length: part.length / road_length,
        };
        let kind = part_kind_line(part.kind);
        let shading = Shading {
            shade: part.shade,
            alpha: part.alpha,
            fade: part.fade,
        };
        let model = |groups| Model {
            groups,
            height: part.height,
            shading,
            y: part.y,
            scale: DVec2::ONE,
        };
        models.push(model(vec![model_line(kind, road, elevate, p)]));
        if part.mirror {
            models.push(model(vec![model_line(
                kind,
                road,
                elevate,
                LineParams { x: -part.x, ..p },
            )]));
        }
    }
    Ok(models)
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
            height,
            shading: Shading {
                shade: city.shade,
                alpha: 1.0,
                fade: 0.0,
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
        groups,
        height: 1.0,
        shading: Shading {
            shade: clouds.shade,
            alpha: 1.0,
            fade: 0.0,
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
    let parallel: Vec<Option<Result<Vec<Model>, LevelError>>> =
        par_map(&level.items, |item| match item {
            Item::Shape(shape) => Some(model_shape(shape, roads_ref, &elevate).map(|m| vec![m])),
            Item::Feature(feature) => Some(model_feature(feature, roads_ref, &elevate)),
            Item::Cityscape(_) | Item::Clouds(_) => None,
        });
    let mut models: Vec<Model> = Vec::new();
    let mut cloud_models: Vec<Model> = Vec::new();
    for (item, modelled) in level.items.iter().zip(parallel) {
        match (item, modelled) {
            (_, Some(result)) => models.extend(result?),
            (Item::Cityscape(city), None) => {
                models.extend(model_cityscape(city, &roads, &mut rng)?);
            }
            (Item::Clouds(c), None) => cloud_models.push(model_clouds(c, &mut rng)),
            (_, None) => {}
        }
    }
    let modelled_ms = started.elapsed().as_millis();
    let meshes = mesh_all(&models);
    let mut opaque = MeshData::default();
    let mut transparent = MeshData::default();
    for (model, mesh) in models.iter().zip(meshes) {
        if model.is_transparent() {
            transparent.append(mesh);
        } else {
            opaque.append(mesh);
        }
    }
    let mut clouds = MeshData::default();
    for mesh in mesh_all(&cloud_models) {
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
    tracing::info!(
        level = %level.name,
        opaque = opaque.triangle_count(),
        transparent = transparent.triangle_count(),
        clouds = clouds.triangle_count(),
        world_radius,
        "modelled level"
    );
    Ok(Models {
        opaque,
        transparent,
        clouds,
        roads: roads.built,
        world_radius,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
