//! Drivey as a library: the road spline, the level modeller that turns a
//! level file into silhouette meshes, the self-driving car, and the
//! settings.  Nothing here touches a window or a GPU.
//!
//! See `HANDOFF.md` at the repository root for the design and the plan.

pub mod air;
pub mod billboard;
pub mod camera;
pub mod car;
pub mod cargen;
pub mod city;
pub mod coast;
pub mod cockpit;
pub mod dashboard;
pub mod grid;
pub mod level;
pub mod levels;
pub mod math;
pub mod mesh;
pub mod night_sky;
pub mod paths;
pub mod road;
pub mod schedule;
pub mod settings;
mod shapes;
pub mod sun;
pub mod train;
pub mod weather;
pub mod west;

pub use car::{Car, Controls, DrivingSide, Sim};
pub use level::{Level, LevelError, Models};
pub use mesh::{MeshData, Star, StarKind, Vertex};
pub use road::{Approximation, Road};
pub use schedule::Schedule;
pub use settings::Settings;
