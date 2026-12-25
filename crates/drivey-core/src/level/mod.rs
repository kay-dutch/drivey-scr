//! Level files: the `<drivey>` XML dialect, parsed into a [`Level`], and
//! the modeller that turns one into silhouette meshes ([`Models`]).

mod expr;
mod model;
mod parse;

use std::collections::HashMap;

use glam::DVec2;
use thiserror::Error;

pub use expr::{ExprError, Scope, Value};
pub use model::Models;

use crate::road::RoadSpec;

/// Something wrong with a level file.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum LevelError {
    /// Not well-formed XML.
    #[error("level file is not well-formed XML: {0}")]
    Xml(#[from] roxmltree::Error),
    /// No `<drivey>` element anywhere in the document.
    #[error("no <drivey> element in the level file")]
    NoDriveyElement,
    /// An attribute's `{expression}` did not evaluate.
    #[error("<{tag}> {attr}={value:?}: {source}")]
    Expr {
        /// Tag of the element.
        tag: String,
        /// Attribute name as written.
        attr: String,
        /// Attribute value as written.
        value: String,
        /// What went wrong.
        #[source]
        source: ExprError,
    },
    /// A road reference where a number was expected.
    #[error("<{tag}> {attr}: road reference where a number was expected")]
    RoadWhereNumber {
        /// Tag of the element.
        tag: String,
        /// Attribute name.
        attr: String,
    },
    /// Something that is not a road reference where one was expected.
    #[error("<{tag}> {attr}={value:?} does not name a road")]
    NotARoad {
        /// Tag of the element.
        tag: String,
        /// Attribute name.
        attr: String,
        /// Attribute value.
        value: String,
    },
    /// A road id that no `<road>` defines.
    #[error("road {0:?} is not defined")]
    UnknownRoad(String),
    /// Roads whose `basis` chain loops.
    #[error("road {0:?} is its own basis, directly or indirectly")]
    RoadCycle(String),
}

/// A parsed level: the palette, the driving parameters, the roads and the
/// things to model along them.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// Display name.
    pub name: String,
    /// The "full" tint of the duotone ramp (RGB 0..1).
    pub tint: [f64; 3],
    /// Sky shade at the zenith.
    pub sky_high: f64,
    /// Sky shade at the horizon.
    pub sky_low: f64,
    /// Background shade (the ground).
    pub ground: f64,
    /// Autopilot speed, m/s.
    pub cruise_speed: f64,
    /// Lane width, metres.
    pub lane_width: f64,
    /// Lanes per direction.
    pub num_lanes: f64,
    /// Camera roll, degrees per second (an addition to Drivey: the Star
    /// Gate spins).
    pub spin: f64,
    /// Whether other cars drive this level (an addition: off in the
    /// Star Gate).
    pub traffic: bool,
    /// Whether the dashboard is the starship cockpit console instead of
    /// the car's (an addition: the Star Gate).
    pub cockpit: bool,
    /// Elevation along the road (an addition: the Star Gate climbs and
    /// dives): a sum of sine waves `amplitude · sin(2π · cycles · t +
    /// phase)` over the loop fraction `t`, as `(amplitude, cycles,
    /// phase)` triples. Whole numbers of cycles keep the loop closed.
    pub profile: Vec<[f64; 3]>,
    /// Every road by id; the main road is `"mainRoad"`.
    pub roads: HashMap<String, RoadSpec>,
    /// Things to model, in document order.
    pub items: Vec<Item>,
}

/// Id of the level's main road (the `<drivey>` root).
pub const MAIN_ROAD: &str = "mainRoad";

impl Level {
    /// Parse a level file.
    pub fn parse(text: &str) -> Result<Level, LevelError> {
        parse::parse(text)
    }

    /// The main road's spec.
    pub fn main_road(&self) -> &RoadSpec {
        self.roads
            .get(MAIN_ROAD)
            .expect("the parser always defines mainRoad")
    }

    /// Height of the road at loop fraction `t`.
    pub fn elevation(&self, t: f64) -> f64 {
        self.profile
            .iter()
            .map(|[a, c, p]| a * (std::f64::consts::TAU * c * t + p).sin())
            .sum()
    }

    /// Slope at loop fraction `t` for a road `length` metres round:
    /// metres climbed per metre travelled.
    pub fn slope(&self, t: f64, length: f64) -> f64 {
        if length <= 0.0 {
            return 0.0;
        }
        self.profile
            .iter()
            .map(|[a, c, p]| {
                a * std::f64::consts::TAU * c * (std::f64::consts::TAU * c * t + p).cos()
            })
            .sum::<f64>()
            / length
    }

    /// Build the meshes.  `seed` drives clock-seeded roads, cityscape
    /// heights and cloud positions, so equal seeds give equal geometry.
    pub fn model(&self, seed: u64) -> Result<Models, LevelError> {
        model::model(self, seed)
    }
}

/// A top-level element of a level.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// Lines along a road extruded into one solid.
    Shape(Shape),
    /// Posts, lamps, wires: parts repeated along a road.
    Feature(Feature),
    /// A grid of square towers away from the road.
    Cityscape(Cityscape),
    /// Random discs high up, drawn as sky.
    Clouds(Clouds),
}

/// `<shape>`: a group of lines sharing shade, height and base.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// The `id` it was given, for features to name in `avoid`.
    pub id: Option<String>,
    /// Shade 0..1 through the duotone ramp.
    pub shade: f64,
    /// Opacity; below 1 goes into the transparent mesh.
    pub alpha: f64,
    /// Darkening with distance (per screen height).
    pub fade: f64,
    /// Base height (z).
    pub y: f64,
    /// Extrusion height.
    pub height: f64,
    /// XY scale of the finished geometry.
    pub scale: DVec2,
    /// The lines.
    pub lines: Vec<Line>,
}

/// How a line is broken up along the road.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// One continuous band.
    Solid,
    /// Bands of `length` every `length + spacing`.
    Dashed,
    /// Discs of radius `width` every `spacing`.
    Dotted,
}

/// `<solid>`, `<dashed>`, `<dotted>`.  Distances in metres along the road.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Solid, dashed or dotted.
    pub kind: LineKind,
    /// Road id.
    pub road: String,
    /// Also at `-x`.
    pub mirror: bool,
    /// Lateral offset from the road centre (positive = left of travel).
    pub x: f64,
    /// Band width (dotted: disc radius).
    pub width: f64,
    /// Start along the road, metres; `None` = loop start.
    pub start: Option<f64>,
    /// End along the road, metres; `None` = loop end.
    pub end: Option<f64>,
    /// Gap (dashed), pitch (dotted) or sample pitch (solid, 0 = adaptive).
    pub spacing: f64,
    /// Dash length (dashed only).
    pub length: f64,
}

/// `<feature>`: parts repeated every `spacing` metres along a road.
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    /// The `id` it was given.
    pub id: Option<String>,
    /// Pitch, metres.
    pub spacing: f64,
    /// Road id.
    pub road: String,
    /// Start along the road, metres.
    pub start: Option<f64>,
    /// End along the road, metres.
    pub end: Option<f64>,
    /// Ids of shapes this feature keeps out of (`avoid`, not in Drivey): a
    /// part whose centre falls inside one of their outlines is left out,
    /// so a street light does not grow through an overpass.
    pub avoid: Vec<String>,
    /// The parts.
    pub parts: Vec<Part>,
}

/// What a feature part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// A dashed line: a box every `spacing`.
    Box,
    /// A dotted line: a disc every `spacing`.
    Disk,
    /// A solid line sampled every `spacing`.
    Wire,
    /// A star every `spacing`: a round point of light facing the camera,
    /// `width` across, at height `y` (not in Drivey; `height` is unused).
    Star,
    /// A big star: a darker disc under a bright four-pointed star,
    /// `width` across the points, turned by `angle` degrees.
    BigStar,
    /// A neutron star: a darker disc `width` across with two twisting
    /// jets, four widths long each, along `angle` degrees from vertical.
    NeutronStar,
}

/// `<box>`, `<disk>`, `<wire>`, `<star>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Box, disk or wire.
    pub kind: PartKind,
    /// Shade.
    pub shade: f64,
    /// Opacity.
    pub alpha: f64,
    /// Distance fade.
    pub fade: f64,
    /// Also at `-x`.
    pub mirror: bool,
    /// Lateral offset.
    pub x: f64,
    /// Width (disc radius for disks, glow diameter for stars).
    pub width: f64,
    /// Base height.
    pub y: f64,
    /// Extrusion height.
    pub height: f64,
    /// Shift along the road, added to the feature's start/end *loop
    /// fractions* (as Drivey.js does; the levels only use 0).
    pub z: f64,
    /// Box length along the road, metres.
    pub length: f64,
    /// On-screen rotation of star sprites, degrees.
    pub angle: f64,
}

/// `<cityscape>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cityscape {
    /// Road to keep clear of.
    pub road: String,
    /// Grid pitch in x.
    pub row_spacing: f64,
    /// Grid pitch in y.
    pub column_spacing: f64,
    /// Tower heights to pick from at random.
    pub heights: Vec<f64>,
    /// Tower footprint side.
    pub width: f64,
    /// No towers within this distance of the road.
    pub proximity: f64,
    /// Grid radius.
    pub radius: f64,
    /// Shade.
    pub shade: f64,
}

/// `<clouds>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Clouds {
    /// Number of discs.
    pub count: i64,
    /// Shade.
    pub shade: f64,
    /// Spread (discs lie at 0.3..0.9 of this radius, per axis).
    pub scale: DVec2,
    /// Height.
    pub altitude: f64,
    /// Disc radius.
    pub cloud_radius: f64,
}
