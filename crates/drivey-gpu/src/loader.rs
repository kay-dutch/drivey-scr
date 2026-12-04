//! Turning a level name into a modelled level with a car on it.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use drivey_core::camera::{Mount, View};
use drivey_core::car::DrivingSide;
use drivey_core::cargen::{CarModel, build_car};
use drivey_core::dashboard::{Dashboard, PARTS};
use drivey_core::settings::Look;
use drivey_core::{Level, Models, Sim, levels};
use glam::DMat4;

use crate::render::CarInstance;

/// A level, modelled, with a car driving on it.
pub struct Loaded {
    /// The name it was asked for.
    pub name: String,
    /// The level as parsed.
    pub level: Level,
    /// Its meshes and roads.
    pub models: Models,
    /// The car on the main road.
    pub sim: Sim,
    /// Car models: index 0 is the own car, then one per other car.
    pub car_models: Vec<CarModel>,
    /// The dashboard's moving parts.
    pub dashboard: Dashboard,
    /// Whether the dashboard is shown at all.
    pub show_dashboard: bool,
    /// How the drive is drawn.
    pub look: Look,
    side: DrivingSide,
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loaded")
            .field("name", &self.name)
            .field("level", &self.level.name)
            .field("pose", &self.sim.pose())
            .finish()
    }
}

impl Loaded {
    /// Advance the cars by a frame interval, and the dashboard with them.
    pub fn step(&mut self, dt: f64) {
        self.sim.step(self.models.main_road(), dt);
        self.dashboard.observe(&self.sim.car);
        self.dashboard.update(self.side);
    }

    /// A car's pose on this level: on the road's height and climb there.
    fn on_road(&self, car: &drivey_core::Car) -> drivey_core::camera::Pose {
        let t = self.sim.along_of(car);
        drivey_core::camera::Pose {
            height: self.level.elevation(t),
            climb: self.level.slope(t, self.models.main_road().length()).atan() * car.road_dir,
            ..car.pose()
        }
    }

    /// The camera's pose: the car's, on the road's profile, rolled by the
    /// level's spin.
    pub fn pose(&self) -> drivey_core::camera::Pose {
        drivey_core::camera::Pose {
            roll: self.level.spin.to_radians() * self.sim.time,
            ..self.on_road(&self.sim.car)
        }
    }

    /// The dashboard's part matrices for `view`: only in the forward
    /// driver's view, and only when switched on.
    pub fn dashboard_matrices(&self, view: &View) -> Option<[DMat4; PARTS]> {
        (self.dashboard_view(view) && !self.level.cockpit)
            .then(|| self.dashboard.matrices(self.sim.car.tilt))
    }

    /// Whether to draw the starship console for `view`: the dashboard on
    /// levels that have one, under the same conditions.
    pub fn cockpit_visible(&self, view: &View) -> bool {
        self.dashboard_view(view) && self.level.cockpit
    }

    /// The forward driver's view with the dashboard switched on.
    fn dashboard_view(&self, view: &View) -> bool {
        self.show_dashboard && view.mount == Mount::Driver && view.yaw == 0.0
    }

    /// The cars to draw for `view`: the others, plus the own car when
    /// the camera is outside it.
    pub fn car_instances(&self, view: &View) -> Vec<CarInstance> {
        let mut cars: Vec<CarInstance> = self
            .sim
            .others
            .iter()
            .enumerate()
            .map(|(i, car)| CarInstance {
                model: i + 1,
                pose: self.on_road(car),
            })
            .collect();
        if matches!(view.mount, Mount::Hood | Mount::Chase) {
            cars.push(CarInstance {
                model: 0,
                pose: self.on_road(&self.sim.car),
            });
        }
        cars
    }
}

/// Where levels come from and how the car is set up.
#[derive(Debug, Clone)]
pub struct Loader {
    /// Read `<name>.html` from here instead of the built-in copy.
    pub levels_dir: Option<PathBuf>,
    /// Which side of the road the car keeps to.
    pub side: DrivingSide,
    /// Cruise speed in mph on the usual levels (see
    /// [`Settings::target_speed`](drivey_core::Settings::target_speed)).
    pub speed_mph: f32,
    /// Other cars on the road.
    pub cars: u32,
    /// Show the dashboard in the driver's view.
    pub dashboard: bool,
    /// How the drive is drawn.
    pub look: Look,
}

impl Loader {
    /// The level text for `name`: a file path as given, a file in
    /// `levels_dir`, or the built-in copy.
    fn text(&self, name: &str) -> Result<String> {
        let as_path = PathBuf::from(name);
        if as_path.is_file() {
            return std::fs::read_to_string(&as_path)
                .with_context(|| format!("reading level {}", as_path.display()));
        }
        if let Some(dir) = &self.levels_dir {
            let path = dir.join(format!("{name}.html"));
            return std::fs::read_to_string(&path)
                .with_context(|| format!("reading level {}", path.display()));
        }
        match levels::builtin(name) {
            Some(b) => Ok(b.text.to_string()),
            None => bail!(
                "unknown level {name:?}; built-in levels: {}",
                levels::BUILTIN
                    .iter()
                    .map(|b| b.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Parse and model `name` with `seed`, and place the car.
    pub fn load(&self, name: &str, seed: u64) -> Result<Loaded> {
        let text = self.text(name)?;
        let level = Level::parse(&text).with_context(|| format!("parsing level {name}"))?;
        let started = Instant::now();
        let models = level
            .model(seed)
            .with_context(|| format!("modelling {}", level.name))?;
        let speed = drivey_core::Settings {
            speed: self.speed_mph,
            ..drivey_core::Settings::default()
        }
        .target_speed(level.cruise_speed);
        let others = if level.traffic {
            self.cars.min(64) as usize
        } else {
            0
        };
        let sim = Sim::new(
            models.main_road(),
            0.0,
            level.lane_width,
            level.num_lanes,
            self.side,
            speed,
            others,
            seed,
        );
        let mut rng = fastrand::Rng::with_seed(seed ^ 0xCA12);
        let car_models: Vec<CarModel> = (0..=others).map(|_| build_car(&mut rng)).collect();
        tracing::info!(
            level = %level.name,
            name,
            seed,
            speed = format_args!("{speed:.1}"),
            cars = others,
            ms = started.elapsed().as_millis(),
            triangles = models.opaque.triangle_count() + models.transparent.triangle_count(),
            "loaded"
        );
        Ok(Loaded {
            name: name.to_string(),
            level,
            models,
            sim,
            car_models,
            dashboard: Dashboard::new(self.side),
            show_dashboard: self.dashboard,
            look: self.look,
            side: self.side,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_and_file_levels_load() {
        let loader = Loader {
            levels_dir: None,
            side: DrivingSide::Right,
            speed_mph: 70.0,
            cars: 3,
            dashboard: true,
            look: Look::Normal,
        };
        let loaded = loader.load("tunnel", 1).unwrap();
        assert_eq!(loaded.level.name, "The Tunnel");
        assert_eq!(loaded.sim.others.len(), 3);
        assert_eq!(loaded.car_models.len(), 4);
        assert_eq!(loaded.car_instances(&View::plain(Mount::Driver)).len(), 3);
        assert_eq!(loaded.car_instances(&View::plain(Mount::Chase)).len(), 4);
        assert!(
            loaded
                .dashboard_matrices(&View::plain(Mount::Driver))
                .is_some()
        );
        assert!(
            loaded
                .dashboard_matrices(&View::plain(Mount::Chase))
                .is_none()
        );
        let side = View {
            mount: Mount::Driver,
            yaw: 1.0,
            level: true,
            fov_y: 1.0,
        };
        assert!(loaded.dashboard_matrices(&side).is_none());
        assert!(loader.load("nope", 1).is_err());
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../levels/City.html");
        assert_eq!(loader.load(path, 1).unwrap().level.name, "The City");
        let dir = Loader {
            levels_dir: Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../../levels").into()),
            side: DrivingSide::Left,
            speed_mph: 70.0,
            cars: 0,
            dashboard: false,
            look: Look::Normal,
        };
        assert!((loaded.sim.cruise_speed - 31.29).abs() < 0.01);
        assert_eq!(dir.load("Overpass", 1).unwrap().level.name, "Overpass");
        assert!(dir.load("nope", 1).is_err());
    }
}
