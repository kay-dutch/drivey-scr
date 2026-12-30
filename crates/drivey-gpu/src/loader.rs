//! Turning a level name into a modelled level with a car on it.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use drivey_core::air::{self, Air};
use drivey_core::billboard::{self, Board};
use drivey_core::camera::{Mount, View};
use drivey_core::car::DrivingSide;
use drivey_core::cargen::{CarModel, build_car};
use drivey_core::coast::{self, Sea};
use drivey_core::dashboard::{Dashboard, PARTS};
use drivey_core::settings::Look;
use drivey_core::train::{self, Trains};
use drivey_core::weather::{self, Forced, Kind, Weather};
use drivey_core::west;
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
    /// The weather, on levels that have it when it is switched on.
    pub weather: Option<Weather>,
    /// The steam trains, on the railway level when traffic is on.
    pub trains: Option<Trains>,
    /// Index of the first train model in `car_models`.
    train_models: usize,
    /// The yachts, and the lighthouse's beam, at sea beside the coast road
    /// or on a level's river.
    pub sea: Option<Sea>,
    /// Index of the first sea model in `car_models`.
    sea_models: usize,
    /// The aircraft overhead.
    pub air: Option<Air>,
    /// Index of the first aircraft model in `car_models`.
    air_models: usize,
    /// The City's billboards (none elsewhere), for their clocks.
    boards: Vec<Board>,
    /// Index of the first clock digit model in `car_models`.
    board_models: usize,
    /// The lamps on what moves, the boats' and the aircraft's, gathered
    /// after each step.
    lamps: Vec<drivey_core::Star>,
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
        self.step_trains(dt);
        self.step_sea(dt);
        self.step_air(dt);
        self.gather_lamps();
        self.dashboard.observe(&self.sim.car);
        self.dashboard.update(self.side);
        self.step_weather(dt);
    }

    /// Drive `seconds` ahead at a fixed 60 Hz, the trains too (for a
    /// dump; the dashboard and the weather are left as they are).
    pub fn drive(&mut self, seconds: f64) {
        let steps = (seconds * 60.0).round().max(0.0) as usize;
        for _ in 0..steps {
            self.sim.step(self.models.main_road(), 1.0 / 60.0);
            self.step_trains(1.0 / 60.0);
            self.step_sea(1.0 / 60.0);
            self.step_air(1.0 / 60.0);
        }
        self.gather_lamps();
    }

    fn gather_lamps(&mut self) {
        self.lamps.clear();
        if let Some(sea) = &self.sea {
            self.lamps.extend_from_slice(sea.lamps());
        }
        if let Some(air) = &self.air {
            self.lamps.extend_from_slice(air.lamps());
        }
    }

    /// Whether the weather suits the yachts, the hot-air balloons and the
    /// blimp (always, without weather).
    fn fair(&self) -> bool {
        self.weather.as_ref().is_none_or(Weather::fair)
    }

    fn step_sea(&mut self, dt: f64) {
        let fair = self.fair();
        if let Some(sea) = &mut self.sea {
            let eye = self.sim.pose();
            sea.watch(eye.position, eye.angle);
            sea.set_fair(fair);
            sea.step(dt);
        }
    }

    fn step_air(&mut self, dt: f64) {
        let fair = self.fair();
        if let Some(air) = &mut self.air {
            let eye = self.sim.pose();
            air.watch(eye.position, eye.angle);
            air.set_fair(fair);
            air.set_clock(crate::clock::local_minutes(), crate::clock::festive_now());
            air.step(dt);
        }
    }

    fn step_trains(&mut self, dt: f64) {
        if let Some(trains) = &mut self.trains {
            let road = self.models.main_road();
            let me = self.sim.along() * road.length();
            let speed = self.sim.car.velocity.length();
            trains.step(dt, road, &self.level, me, speed);
        }
    }

    /// The trains' steam now (none off the railway).
    pub fn smoke(&self) -> &[drivey_core::weather::Streak] {
        self.trains.as_ref().map_or(&[], |t| t.smoke())
    }

    /// Lights on what moves: the boats' lamps and holiday bulbs, the
    /// aircraft's lamps.
    pub fn lamps(&self) -> &[drivey_core::Star] {
        &self.lamps
    }

    /// Advance the weather by `dt` seconds where the car is now (done by
    /// [`Loaded::step`]; a dump that drives ahead in one go calls it once).
    pub fn step_weather(&mut self, dt: f64) {
        let pose = self.pose();
        let eye = pose.position.extend(pose.height + EYE_HEIGHT);
        let velocity = self.sim.car.velocity;
        if let Some(w) = &mut self.weather {
            w.step(dt, eye, pose.angle, velocity);
        }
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
    /// level's spin; on the railway raised to a coach window's height.
    pub fn pose(&self) -> drivey_core::camera::Pose {
        let on_road = self.on_road(&self.sim.car);
        let lift = if train::runs_on(&self.level) {
            train::EYE_LIFT
        } else {
            0.0
        };
        drivey_core::camera::Pose {
            roll: self.level.spin.to_radians() * self.sim.time,
            height: on_road.height + lift,
            ..on_road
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

    /// The cars to draw for `view`: the others, any train and what moves
    /// at sea, plus the
    /// own car when the camera is outside it (not on the railway, which
    /// has trains instead of cars).
    pub fn car_instances(&self, view: &View) -> Vec<CarInstance> {
        let mut cars: Vec<CarInstance> = self
            .sim
            .others
            .iter()
            .enumerate()
            .map(|(i, car)| CarInstance {
                model: i + 1,
                pose: self.on_road(car),
                glow: 0.0,
            })
            .collect();
        if let Some(trains) = &self.trains {
            cars.extend(
                trains
                    .wagons(self.models.main_road(), &self.level)
                    .into_iter()
                    .map(|(wagon, pose)| CarInstance {
                        model: self.train_models + wagon.model(),
                        pose,
                        glow: 0.0,
                    }),
            );
        }
        if let Some(sea) = &self.sea {
            cars.extend(sea.poses().into_iter().map(|(model, pose)| CarInstance {
                model: self.sea_models + model,
                pose,
                glow: 0.0,
            }));
        }
        if let Some(air) = &self.air {
            cars.extend(
                air.instances()
                    .into_iter()
                    .map(|(model, pose, glow)| CarInstance {
                        model: self.air_models + model,
                        pose,
                        glow,
                    }),
            );
        }
        if !self.boards.is_empty() {
            let minutes = crate::clock::local_minutes();
            cars.extend(
                billboard::clock_poses(&self.boards, minutes)
                    .into_iter()
                    .map(|(digit, pose)| CarInstance {
                        model: self.board_models + digit,
                        pose,
                        glow: 0.0,
                    }),
            );
        }
        if matches!(view.mount, Mount::Hood | Mount::Chase) && !train::runs_on(&self.level) {
            cars.push(CarInstance {
                model: 0,
                pose: self.on_road(&self.sim.car),
                glow: 0.0,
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
    /// Rain, snow and storms now and then.
    pub weather: bool,
}

/// About where the eye is above the road, metres (the rain and snow travel
/// with it).
const EYE_HEIGHT: f64 = 1.2;

/// Weather wanted regardless of the clock, from `DRIVEY_WEATHER`: `clear`,
/// `rain`, `storm`, `snow` or `lightning` (for renders).
fn forced_weather() -> Option<Forced> {
    let value = std::env::var("DRIVEY_WEATHER").ok()?;
    match value.trim().to_ascii_lowercase().as_str() {
        "clear" => Some(Forced::Clear),
        "rain" => Some(Forced::Kind(Kind::Rain)),
        "storm" => Some(Forced::Kind(Kind::Storm)),
        "snow" => Some(Forced::Kind(Kind::Snow)),
        "lightning" => Some(Forced::Lightning),
        "meteor" => Some(Forced::Meteor),
        "comet" => Some(Forced::Comet),
        "" => None,
        other => {
            tracing::warn!(value = other, "DRIVEY_WEATHER not understood");
            None
        }
    }
}

/// `DRIVEY_TRAIN=<metres>`: the first train appears at once, that far
/// ahead, for checking by eye.
fn forced_train() -> Option<f64> {
    let value = std::env::var("DRIVEY_TRAIN").ok()?;
    match value.trim().parse::<f64>() {
        Ok(metres) if metres > 0.0 => Some(metres),
        _ => {
            tracing::warn!(value, "DRIVEY_TRAIN not understood (metres ahead)");
            None
        }
    }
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
        let mut models = level
            .model(seed)
            .with_context(|| format!("modelling {}", level.name))?;
        let speed = drivey_core::Settings {
            speed: self.speed_mph,
            ..drivey_core::Settings::default()
        }
        .target_speed(level.cruise_speed);
        let railway = train::runs_on(&level);
        let others = if level.traffic && !railway {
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
        let mut sim = sim;
        if railway {
            sim.put_on_rails(models.main_road());
        }
        let mut rng = fastrand::Rng::with_seed(seed ^ 0xCA12);
        let mut car_models: Vec<CarModel> = (0..=others).map(|_| build_car(&mut rng)).collect();
        let train_models = car_models.len();
        // Trains when there is traffic at all; on the other track: the car
        // keeps `lane_width / 2` to its side of the centre line.
        let trains = (railway && level.traffic && self.cars > 0).then(|| {
            car_models.extend(train::build_models());
            let lane = -self.side.sign() * level.lane_width * 0.5;
            let towns = west::town_places(models.main_road(), seed);
            Trains::new(seed, lane, forced_train()).keeping_clear_of(&towns, west::TOWN_REACH)
        });
        let sea_models = car_models.len();
        let sea = coast::water(&level).and_then(|water| {
            let river = models.roads.get("river");
            let sea = match water {
                coast::Water::Sea => Sea::new(models.main_road(), seed),
                coast::Water::River { surface } => {
                    Sea::on_river(river?, models.main_road(), surface, seed)
                }
            };
            car_models.extend(coast::build_models(seed, water));
            Some(sea)
        });
        let air_models = car_models.len();
        let air = air::craft(&level).map(|craft| {
            car_models.extend(air::build_models(craft, seed));
            Air::new(craft, models.main_road(), seed)
        });
        // The City's billboard pictures; their clocks' digits are posed
        // each frame.
        let board_models = car_models.len();
        let boards = if billboard::runs_on(&level) {
            let festive = crate::clock::festive_now();
            let boards = billboard::boards(&level, models.main_road(), seed, festive);
            models.add_scenery(billboard::scenery(&boards, seed));
            car_models.extend(billboard::digit_models());
            boards
        } else {
            Vec::new()
        };
        let weather = (self.weather && weather::suits(&level)).then(|| {
            // The clouds spread over the main road and well past it.
            let road = models.main_road();
            let points: Vec<glam::DVec2> =
                (0..64).map(|i| road.point(f64::from(i) / 64.0)).collect();
            let center = points.iter().copied().sum::<glam::DVec2>() / points.len() as f64;
            let reach = points
                .iter()
                .map(|p| p.distance(center))
                .fold(0.0, f64::max);
            let mut w = Weather::new(
                center,
                reach,
                // The original's time keeps the level's classic colours,
                // its clouds too.
                if self.look == Look::Cartoon && !crate::clock::classic() {
                    weather::CloudLook::in_cartoon()
                } else {
                    weather::CloudLook::of(&level)
                },
                seed,
                crate::clock::unix_now(),
                crate::clock::place_now(),
                crate::clock::snows_now(),
                forced_weather(),
            );
            w.hold_sun(crate::clock::held());
            w
        });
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
        let mut loaded = Loaded {
            name: name.to_string(),
            level,
            models,
            sim,
            car_models,
            dashboard: Dashboard::new(self.side),
            show_dashboard: self.dashboard,
            look: self.look,
            weather,
            trains,
            train_models,
            sea,
            sea_models,
            air,
            air_models,
            boards,
            board_models,
            lamps: Vec::new(),
            side: self.side,
        };
        // The pleasure craft start where the weather wants them.
        loaded.step_sea(0.0);
        loaded.step_air(0.0);
        loaded.gather_lamps();
        Ok(loaded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_railway_has_trains_instead_of_cars() {
        let loader = Loader {
            levels_dir: None,
            side: DrivingSide::Right,
            speed_mph: 70.0,
            cars: 8,
            dashboard: false,
            look: Look::Normal,
            weather: false,
        };
        let mut loaded = loader.load("TrainTracks", 4).unwrap();
        assert!(loaded.sim.others.is_empty());
        assert!(loaded.trains.is_some());
        // The camera rides at a coach window's height.
        let lift = loaded.pose().height - loaded.on_road(&loaded.sim.car).height;
        assert!((lift - train::EYE_LIFT).abs() < 1e-9);
        // The own car plus an engine, a tender and a coach; then the
        // balloons overhead.
        let air = loaded.air_models;
        assert_eq!(air, 4);
        assert!(loaded.air.is_some() && loaded.car_models.len() > air);
        let trains = |cars: Vec<CarInstance>| -> Vec<CarInstance> {
            cars.into_iter().filter(|c| c.model < air).collect()
        };
        assert!(trains(loaded.car_instances(&View::plain(Mount::Chase))).is_empty());
        // The first train comes within a minute and a half, with steam.
        let mut seen = false;
        for _ in 0..90 {
            loaded.drive(1.0);
            let cars = trains(loaded.car_instances(&View::plain(Mount::Driver)));
            if !cars.is_empty() {
                assert!(cars.iter().all(|c| (1..4).contains(&c.model)));
                assert!(!loaded.smoke().is_empty());
                seen = true;
                break;
            }
        }
        assert!(seen);
        // No traffic, no trains.
        let quiet = Loader { cars: 0, ..loader };
        assert!(quiet.load("TrainTracks", 4).unwrap().trains.is_none());
    }

    #[test]
    fn built_in_and_file_levels_load() {
        let loader = Loader {
            levels_dir: None,
            side: DrivingSide::Right,
            speed_mph: 70.0,
            cars: 3,
            dashboard: true,
            look: Look::Normal,
            weather: true,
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
            weather: false,
        };
        assert!((loaded.sim.cruise_speed - 31.29).abs() < 0.01);
        assert_eq!(dir.load("Overpass", 1).unwrap().level.name, "Overpass");
        // Weather where the sky is open, when it is on.
        assert!(loaded.weather.is_none());
        assert!(dir.load("Overpass", 1).unwrap().weather.is_none());
        assert!(loader.load("IndustrialZone", 1).unwrap().weather.is_some());
        assert!(dir.load("nope", 1).is_err());
    }
}
