//! The car: a point with velocity and heading that steers itself along the
//! road.  Port of Drivey.js `Car.js`, with the random numbers made explicit
//! and the road passed in rather than held.

use std::f64::consts::{PI, TAU};

use glam::DVec2;

use crate::camera::Pose;
use crate::math::lerp;
use crate::road::{Approximation, Road};

/// Driver input.  The defaults are no input at all: the autopilot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    /// Steering, −1 (right) … +1 (left).
    pub steer: f64,
    /// Gas pedal 0…1.
    pub gas: f64,
    /// Brake pedal 0…1.
    pub brake: f64,
    /// Handbrake 0…1 (≥ 0.9 locks the wheels).
    pub handbrake: f64,
    /// How much `steer` shifts the autopilot's lane.
    pub auto_steer_sensitivity: f64,
    /// Scales the cruise speed.
    pub cruise_speed_multiplier: f64,
    /// Lateral shift of the lane the autopilot follows, metres.
    pub lane_shift: f64,
}

impl Default for Controls {
    fn default() -> Self {
        Controls {
            steer: 0.0,
            gas: 0.0,
            brake: 0.0,
            handbrake: 0.0,
            auto_steer_sensitivity: 1.0,
            cruise_speed_multiplier: 1.0,
            lane_shift: 0.0,
        }
    }
}

/// Which side of the road to drive on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DrivingSide {
    /// `drivingSide = -1` in Drivey.js (the default).
    #[default]
    Right,
    /// `drivingSide = 1`.
    Left,
}

impl DrivingSide {
    /// The sign Drivey.js multiplies lane offsets by.
    pub fn sign(self) -> f64 {
        match self {
            DrivingSide::Right => -1.0,
            DrivingSide::Left => 1.0,
        }
    }
}

/// How far ahead the autopilot aims, metres.
const LOOK_AHEAD: f64 = 20.0;

/// A car on the road.
#[derive(Debug, Clone, PartialEq)]
pub struct Car {
    /// Position in the XY plane.
    pub position: DVec2,
    /// Velocity, m/s.
    pub velocity: DVec2,
    last_velocity: DVec2,
    /// Heading, radians counter-clockwise from +x.
    pub angle: f64,
    /// Roll (×π radians), from lateral acceleration.
    pub tilt: f64,
    /// Pitch (×π radians), from longitudinal acceleration.
    pub pitch: f64,
    tilt_v: f64,
    pitch_v: f64,
    lane_offset: f64,
    weaving: f64,
    road_pos: f64,
    /// +1 with the road's direction, −1 against it.
    pub road_dir: f64,
    accelerate: f64,
    handbrake: f64,
    steer_to: f64,
    /// Current steering, radians of heading change per metre travelled.
    pub steer_pos: f64,
    sliding: bool,
}

impl Car {
    /// Put a car on `road` at loop fraction `along`, in a random lane
    /// (`lane_width · (0.5 + floor(rand · num_lanes))`) with a little random
    /// weave, heading with the road (`road_dir = 1`) or against it, at
    /// `initial_speed`.
    #[allow(clippy::too_many_arguments)]
    pub fn place(
        road: &Road,
        along: f64,
        lane_width: f64,
        num_lanes: f64,
        side: DrivingSide,
        road_dir: f64,
        initial_speed: f64,
        rng: &mut fastrand::Rng,
    ) -> Car {
        let lane_offset = lane_width * (0.5 + (rng.f64() * num_lanes).floor());
        let weaving = (rng.f64() - 0.5) * 0.5 * lane_width;
        let position = road.point(along)
            + road.normal(along) * ((lane_offset + weaving) * road_dir * side.sign());
        let tangent = road.tangent(along) * road_dir;
        let velocity = tangent * initial_speed;
        Car {
            position,
            velocity,
            last_velocity: velocity,
            angle: tangent.y.atan2(tangent.x),
            tilt: 0.0,
            pitch: 0.0,
            tilt_v: 0.0,
            pitch_v: 0.0,
            lane_offset,
            weaving,
            road_pos: 0.0,
            road_dir,
            accelerate: 0.0,
            handbrake: 0.0,
            steer_to: 0.0,
            steer_pos: 0.0,
            sliding: false,
        }
    }

    /// Advance `step` seconds.  With `cruise_speed > 0` the autopilot
    /// steers along the road and holds that speed (m/s); otherwise the
    /// controls drive.
    #[allow(clippy::too_many_arguments)]
    pub fn drive(
        &mut self,
        step: f64,
        cruise_speed: f64,
        controls: &Controls,
        side: DrivingSide,
        road: &Road,
        approximation: &Approximation,
        rng: &mut fastrand::Rng,
    ) {
        if cruise_speed > 0.0 {
            self.road_pos += 3.0 * step * controls.steer * controls.auto_steer_sensitivity;
            if self.road_pos > 0.1 {
                self.road_pos -= step;
            } else if self.road_pos < -0.1 {
                self.road_pos += step;
            }
            if controls.handbrake < 0.9 {
                self.weaving += (rng.f64() - 0.5) * 0.025;
                self.weaving *= 0.999;
            }
            let offset = (self.lane_offset + self.weaving + controls.lane_shift) * side.sign();
            self.auto_steer(step, offset, road, approximation);
            self.match_speed(cruise_speed * controls.cruise_speed_multiplier);
        } else {
            let diff = -self.steer_to.signum() * 0.0002 * self.velocity.length() * step;
            if diff.abs() >= self.steer_to.abs() {
                self.steer_to = 0.0;
            } else {
                self.steer_to += diff;
            }
            // Manual steering sensitivity of the keyboard scheme.
            self.steer_to += controls.steer * 0.025 * step;
            self.accelerate = 0.0;
        }
        self.handbrake = controls.handbrake;
        self.accelerate += controls.brake * -2.0 + controls.gas;
        self.advance(step);
    }

    fn auto_steer(&mut self, step: f64, offset: f64, road: &Road, approximation: &Approximation) {
        // Aim at the road 20 m ahead of where we are going.
        let dir = if self.velocity.length() > 0.0 {
            self.velocity.normalize()
        } else {
            self.dir()
        };
        let future = self.position + dir * LOOK_AHEAD;
        let along = approximation.nearest(future);
        let target = road.point(along) - self.position
            + road.normal(along) * (4.0 * self.road_pos + self.road_dir * offset);

        // Mix it with the road's direction there.
        let mut tangent = road.tangent(along) * self.road_dir;
        if target.length() > 0.0 {
            tangent = tangent.lerp(target, 0.1);
        }

        // The heading error, wrapped to ±π and capped at 1 radian …
        let mut new_angle = tangent.y.atan2(tangent.x) - self.angle;
        while new_angle > PI {
            new_angle -= TAU;
        }
        while new_angle < -PI {
            new_angle += TAU;
        }
        if new_angle.abs() > 1.0 {
            new_angle /= new_angle.abs();
        }
        // … becomes a small steering request, low-pass filtered.
        let mut steer_to = new_angle / ((target.length() * 0.5).min(50.0) + 1.0);
        if steer_to.abs() > 0.02 {
            steer_to *= 0.02 / steer_to.abs();
        }
        self.steer_to = lerp(self.steer_to, steer_to, (step * 10.0).min(1.0));
    }

    /// Move the car to the outermost lane on its side of the road (the
    /// kerb-side one, where cruising traffic keeps), keeping its weave.
    fn take_outer_lane(
        &mut self,
        road: &Road,
        along: f64,
        lane_width: f64,
        num_lanes: f64,
        side: DrivingSide,
    ) {
        self.lane_offset = lane_width * (0.5 + (num_lanes.ceil() - 1.0).max(0.0));
        self.position = road.point(along)
            + road.normal(along)
                * ((self.lane_offset + self.weaving) * self.road_dir * side.sign());
    }

    /// Put the car on its track at loop fraction `t` of `road`, heading
    /// along it at its present speed: no weaving, no sliding.
    fn hold_track(&mut self, road: &Road, t: f64, side: DrivingSide) {
        let tangent = road.tangent(t) * self.road_dir;
        let speed = self.velocity.length();
        self.position =
            road.point(t) + road.normal(t) * (self.lane_offset * self.road_dir * side.sign());
        self.velocity = tangent * speed;
        self.angle = tangent.y.atan2(tangent.x);
        self.weaving = 0.0;
        self.sliding = false;
    }

    /// Hold `speed`.  Drivey.js set `accelerate = speed / v` above the
    /// target, which with `acc = 10·accelerate − 0.1·v` settles at
    /// `10·√speed` (91 mph for the usual 16.7 m/s).  This holds the target
    /// itself: the drag equilibrium `0.01·speed` plus a proportional term.
    fn match_speed(&mut self, speed: f64) {
        let v = self.velocity.length();
        self.accelerate = (0.01 * speed + 0.1 * (speed - v)).clamp(0.0, 1.0);
    }

    /// Unit heading vector.
    pub fn dir(&self) -> DVec2 {
        DVec2::new(self.angle.cos(), self.angle.sin())
    }

    fn advance(&mut self, t: f64) {
        if t <= 0.0 {
            return;
        }
        let dir = self.dir();
        let acc = dir * (self.accelerate * 10.0) + self.velocity * -0.1;
        let mut new_velocity = dir * (self.velocity + acc * t).dot(dir);
        if self.handbrake >= 0.9 {
            new_velocity = DVec2::ZERO;
        }
        let change = (new_velocity - self.velocity).length() / t;
        if !self.sliding && change > 750.0 {
            self.sliding = true;
        } else if self.sliding && change < 50.0 {
            self.sliding = false;
        }
        if self.sliding {
            let friction = (new_velocity - self.velocity).normalize_or_zero() * 20.0;
            self.velocity += friction * t;
        } else {
            self.velocity = new_velocity;
        }

        let spin = self.velocity.dot(dir) * self.steer_pos * if self.sliding { 0.5 } else { 1.0 };
        self.angle += spin * t;
        self.position += self.velocity * t;

        // Second-order springs for roll and pitch from the acceleration.
        let velocity_diff = self.velocity - self.last_velocity;
        let left = DVec2::new(-dir.y, dir.x);
        self.tilt_v +=
            (self.tilt_v * -0.2 + velocity_diff.dot(left) * 0.001 / t - self.tilt) * t * 20.0;
        self.tilt += self.tilt_v * t;
        self.pitch_v +=
            (self.pitch_v * -0.2 + velocity_diff.dot(dir) * 0.001 / t - self.pitch) * t * 20.0;
        self.pitch += self.pitch_v * t;

        self.steer_to = self.steer_to.clamp(-TAU / 50.0, TAU / 50.0);
        self.steer_pos = self.steer_to;
        self.last_velocity = self.velocity;
    }

    /// Where the cameras mount.
    pub fn pose(&self) -> Pose {
        Pose {
            position: self.position,
            angle: self.angle,
            tilt: self.tilt,
            pitch: self.pitch,
            roll: 0.0,
            height: 0.0,
            climb: 0.0,
        }
    }
}

/// Metres of road kept free ahead of the car, and behind it, when the
/// cars going its way are placed.
pub const CLEAR_AHEAD: f64 = 250.0;
/// See [`CLEAR_AHEAD`].
pub const CLEAR_BEHIND: f64 = 80.0;

/// Draws before a car's place is taken even if it is not clear (a short
/// road with many cars).
const PLACE_TRIES: usize = 32;

/// Whether a car at loop fraction `at` is clear of one at `along` on a
/// loop `length` metres long.
fn clear_of(along: f64, at: f64, length: f64) -> bool {
    let ahead = (at - along).rem_euclid(1.0) * length;
    ahead >= CLEAR_AHEAD && length - ahead >= CLEAR_BEHIND
}

/// Samples of the main road the autopilot steers by (Drivey.js uses
/// 10 000).
pub const AUTOPILOT_RESOLUTION: usize = 10_000;

/// A car driving itself around a road, with Drivey's frame timing, and
/// the other cars on it.
#[derive(Debug, Clone)]
pub struct Sim {
    /// The car.
    pub car: Car,
    /// The other cars, each on the autopilot, half of them the other way.
    pub others: Vec<Car>,
    approximation: Approximation,
    /// Autopilot speed, m/s (the level's `cruise-speed`).
    pub cruise_speed: f64,
    /// Which side of the road.
    pub side: DrivingSide,
    /// Driver input; default is none.
    pub controls: Controls,
    last_delta: f64,
    rng: fastrand::Rng,
    /// Simulated time so far, seconds.
    pub time: f64,
    /// Metres along the road of a car held to its track (see
    /// [`Sim::put_on_rails`]), or `None` on a road.
    rails: Option<f64>,
}

impl Sim {
    /// Place a car at loop fraction `along` of `road` and get ready to
    /// drive at `cruise_speed` in the outermost lane, with `others` more
    /// cars at random places and lanes, each heading with or against the
    /// road at random.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        road: &Road,
        along: f64,
        lane_width: f64,
        num_lanes: f64,
        side: DrivingSide,
        cruise_speed: f64,
        others: usize,
        seed: u64,
    ) -> Sim {
        let mut rng = fastrand::Rng::with_seed(seed);
        let mut car = Car::place(
            road,
            along,
            lane_width,
            num_lanes,
            side,
            1.0,
            cruise_speed,
            &mut rng,
        );
        car.take_outer_lane(road, along, lane_width, num_lanes, side);
        let length = road.length();
        let others = (0..others)
            .map(|_| {
                let dir = if rng.f64() < 0.5 { 1.0 } else { -1.0 };
                // Every car keeps the same speed, so one placed just ahead
                // in our direction would stay there for the whole drive:
                // keep those clear of the car (as far as the road allows).
                let mut at = rng.f64();
                for _ in 0..PLACE_TRIES {
                    if dir < 0.0 || clear_of(along, at, length) {
                        break;
                    }
                    at = rng.f64();
                }
                Car::place(
                    road,
                    at,
                    lane_width,
                    num_lanes,
                    side,
                    dir,
                    cruise_speed,
                    &mut rng,
                )
            })
            .collect();
        Sim {
            car,
            others,
            approximation: road.approximate(AUTOPILOT_RESOLUTION),
            cruise_speed,
            side,
            controls: Controls::default(),
            last_delta: 0.0,
            rng,
            time: 0.0,
            rails: None,
        }
    }

    /// Hold the car to its track from now on, as on a railway: it moves
    /// exactly along its lane at the speed the autopilot keeps, without
    /// weaving or sliding wide on a bend.
    pub fn put_on_rails(&mut self, road: &Road) {
        let s = self.along() * road.length();
        self.rails = Some(s);
        self.car.hold_track(road, self.along(), self.side);
    }

    /// Advance by a real frame interval `dt` (seconds).  Like Drivey.js,
    /// the step is capped at 0.1 s and smoothed against the last one.
    pub fn step(&mut self, road: &Road, dt: f64) {
        let delta = lerp(self.last_delta, dt.clamp(0.0, 0.1), 0.5);
        self.last_delta = delta;
        self.time += delta;
        self.car.drive(
            delta,
            self.cruise_speed,
            &self.controls,
            self.side,
            road,
            &self.approximation,
            &mut self.rng,
        );
        if let Some(s) = &mut self.rails {
            let length = road.length();
            let speed = self.car.velocity.length();
            *s = (*s + speed * delta * self.car.road_dir).rem_euclid(length);
            self.car.hold_track(road, *s / length, self.side);
        }
        let autopilot = Controls::default();
        for other in &mut self.others {
            other.drive(
                delta,
                self.cruise_speed,
                &autopilot,
                self.side,
                road,
                &self.approximation,
                &mut self.rng,
            );
        }
    }

    /// Simulate `seconds` at a fixed 60 Hz.
    pub fn run(&mut self, road: &Road, seconds: f64) {
        let steps = (seconds * 60.0).round().max(0.0) as usize;
        for _ in 0..steps {
            self.step(road, 1.0 / 60.0);
        }
    }

    /// Loop fraction of the road nearest the car.
    pub fn along(&self) -> f64 {
        self.approximation.nearest(self.car.position)
    }

    /// Loop fraction of the road nearest `car` (one of ours or another).
    pub fn along_of(&self, car: &Car) -> f64 {
        self.approximation.nearest(car.position)
    }

    /// The car's pose for the cameras.
    pub fn pose(&self) -> Pose {
        self.car.pose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::fract;

    fn circle(radius: f64) -> Road {
        Road::new(
            (0..16)
                .map(|i| {
                    let a = i as f64 / 16.0 * TAU;
                    DVec2::new(radius * a.cos(), radius * a.sin())
                })
                .collect(),
        )
    }

    /// A long, thin loop: two 2 km straights joined by tight ends.
    fn stadium() -> Road {
        let mut pts = Vec::new();
        for i in 0..=8 {
            pts.push(DVec2::new(-1000.0 + 250.0 * i as f64, -100.0));
        }
        pts.push(DVec2::new(1150.0, 0.0));
        for i in 0..=8 {
            pts.push(DVec2::new(1000.0 - 250.0 * i as f64, 100.0));
        }
        pts.push(DVec2::new(-1150.0, 0.0));
        Road::new(pts)
    }

    fn lane_error(sim: &Sim, road: &Road, lane_width: f64) -> f64 {
        let t = sim.along();
        let offset = (sim.car.position - road.point(t)).dot(road.normal(t));
        // Right-hand driving: the lane centre is at −lane_width/2, the weave
        // adds up to ±lane_width/4 at the start and wanders slowly after.
        (offset + lane_width / 2.0).abs()
    }

    #[test]
    fn no_car_starts_just_ahead_going_our_way() {
        let road = stadium();
        let length = road.length();
        for seed in 0..200 {
            let sim = Sim::new(&road, 0.3, 3.0, 2.0, DrivingSide::Right, 30.0, 8, seed);
            let along = sim.along();
            for other in sim.others.iter().filter(|c| c.road_dir > 0.0) {
                let ahead = (sim.along_of(other) - along).rem_euclid(1.0) * length;
                // A metre of slack for the nearest-point lookup and weave.
                assert!(
                    ahead > CLEAR_AHEAD - 1.0 && length - ahead > CLEAR_BEHIND - 1.0,
                    "seed {seed}: a car {ahead:.0} m ahead"
                );
            }
        }
    }

    #[test]
    fn the_car_keeps_to_the_outer_lane_and_the_others_use_both() {
        let road = stadium();
        let mut inner = 0;
        for seed in 1..=20 {
            for side in [DrivingSide::Right, DrivingSide::Left] {
                let sim = Sim::new(&road, 0.02, 3.0, 2.0, side, 16.0, 8, seed);
                assert_eq!(sim.car.lane_offset, 4.5, "seed {seed}");
                let t = sim.along();
                let offset = (sim.car.position - road.point(t)).dot(road.normal(t));
                assert!(
                    (offset * side.sign() - 4.5).abs() <= 0.75,
                    "seed {seed}: {offset} m"
                );
                inner += sim.others.iter().filter(|c| c.lane_offset == 1.5).count();
            }
        }
        assert!(inner > 0, "the other cars use the inner lane too");
        // One lane, or none, as before.
        let sim = Sim::new(&road, 0.02, 3.0, 1.0, DrivingSide::Right, 16.0, 0, 1);
        assert_eq!(sim.car.lane_offset, 1.5);
        let sim = Sim::new(&road, 0.02, 0.0, 0.0, DrivingSide::Right, 16.0, 0, 1);
        assert_eq!(sim.car.lane_offset, 0.0);
    }

    #[test]
    fn holds_its_lane_on_a_straight() {
        let road = stadium();
        let lane = 3.0;
        let mut sim = Sim::new(&road, 0.02, lane, 1.0, DrivingSide::Right, 16.0, 0, 5);
        let start = sim.along();
        let mut worst = 0.0f64;
        for _ in 0..600 {
            sim.step(&road, 1.0 / 60.0);
            worst = worst.max(lane_error(&sim, &road, lane));
            let heading = sim.car.dir().dot(road.tangent(sim.along()));
            assert!(heading > 0.95, "heading {heading}");
        }
        assert!(worst < 1.5, "left the lane by {worst} m");
        // 10 s at the cruise speed of 16 m/s, held by the controller.
        let travelled = fract(sim.along() - start) * road.length();
        assert!((140.0..180.0).contains(&travelled), "{travelled}");
        assert!(
            (sim.car.velocity.length() - 16.0).abs() < 0.5,
            "{}",
            sim.car.velocity.length()
        );
        assert!(sim.car.tilt.abs() < 0.05 && sim.car.pitch.abs() < 0.05);
    }

    #[test]
    fn a_car_keeps_its_lane_round_the_coast_roads_bends() {
        // The seeds whose roads had the tightest bends before the level's
        // windiness came down from 0.3 to 0.2 (one left its lane by 11 m).
        let level = crate::level::Level::builtin("CliffsideBeach")
            .unwrap()
            .unwrap();
        for seed in [1, 6, 9] {
            let models = level.model(seed).unwrap();
            let road = models.main_road();
            let mut sim = Sim::new(road, 0.0, 3.0, 2.0, DrivingSide::Right, 31.29, 0, seed);
            let mut offsets = Vec::new();
            for i in 0..(130 * 30) {
                sim.step(road, 1.0 / 30.0);
                if i >= 10 * 30 {
                    let t = sim.along();
                    offsets.push((sim.car.position - road.point(t)).dot(road.normal(t)));
                }
            }
            let mut sorted = offsets.clone();
            sorted.sort_by(f64::total_cmp);
            let lane = sorted[sorted.len() / 2];
            let worst = offsets.iter().map(|o| (o - lane).abs()).fold(0.0, f64::max);
            assert!(worst < 1.5, "seed {seed}: {worst} m from its lane");
        }
    }

    #[test]
    fn a_car_on_rails_keeps_to_its_track() {
        let level = crate::level::Level::builtin("TrainTracks")
            .unwrap()
            .unwrap();
        let models = level.model(2).unwrap();
        let road = models.main_road();
        let mut sim = Sim::new(road, 0.0, 5.0, 1.0, DrivingSide::Right, 18.8, 0, 2);
        sim.put_on_rails(road);
        let samples: Vec<DVec2> = (0..20_000)
            .map(|i| road.point(f64::from(i) / 20_000.0))
            .collect();
        let mut travelled = 0.0;
        let mut last = sim.car.position;
        for i in 0..(300 * 30) {
            sim.step(road, 1.0 / 30.0);
            travelled += sim.car.position.distance(last);
            last = sim.car.position;
            if i % 30 != 0 {
                continue;
            }
            let d = samples
                .iter()
                .map(|p| p.distance(sim.car.position))
                .fold(f64::INFINITY, f64::min);
            assert!((d - 2.5).abs() < 0.1, "{d} m from the centre line");
        }
        // It kept its speed round the loop.
        assert!(travelled > 300.0 * 18.0, "{travelled} m");
    }

    #[test]
    fn steers_around_a_circle() {
        let road = circle(150.0);
        let lane = 3.0;
        let mut sim = Sim::new(&road, 0.0, lane, 1.0, DrivingSide::Right, 16.0, 6, 9);
        let mut worst = 0.0f64;
        let mut laps = 0.0;
        let mut last = sim.along();
        for _ in 0..(60 * 90) {
            sim.step(&road, 1.0 / 60.0);
            let now = sim.along();
            if now < last - 0.5 {
                laps += 1.0;
            }
            last = now;
            worst = worst.max(lane_error(&sim, &road, lane));
        }
        // 90 s at 16 m/s ≈ 1440 m, the circle is 942 m round.
        assert!(laps >= 1.0, "{laps}");
        assert!(worst < 2.5, "left the lane by {worst} m");
        assert!(sim.car.tilt.is_finite() && sim.car.pitch.is_finite());
        // Driving on the right of a counter-clockwise circle: outside.
        assert!(sim.car.position.length() > 150.0);
        // The others keep to the road too, on the outside when they go
        // the same way and on the inside when they come the other way.
        assert_eq!(sim.others.len(), 6);
        assert!(
            sim.others.iter().any(|c| c.road_dir < 0.0)
                && sim.others.iter().any(|c| c.road_dir > 0.0)
        );
        for other in &sim.others {
            let r = other.position.length();
            assert!((r - 150.0).abs() < 4.0, "{r}");
            assert!(
                (r > 150.0) == (other.road_dir > 0.0),
                "{r} {}",
                other.road_dir
            );
            assert!((other.velocity.length() - 16.0).abs() < 1.0);
        }
    }

    #[test]
    fn left_hand_traffic_and_run_are_consistent() {
        let road = circle(150.0);
        let mut left = Sim::new(&road, 0.0, 3.0, 1.0, DrivingSide::Left, 16.0, 0, 9);
        left.run(&road, 20.0);
        assert!(left.car.position.length() < 150.0);
        assert!((left.time - 20.0).abs() < 0.2, "{}", left.time);
        let mut again = Sim::new(&road, 0.0, 3.0, 1.0, DrivingSide::Left, 16.0, 0, 9);
        again.run(&road, 20.0);
        assert_eq!(left.car, again.car);
    }

    #[test]
    fn handbrake_stops_and_big_steps_are_capped() {
        let road = circle(150.0);
        let mut sim = Sim::new(&road, 0.0, 3.0, 1.0, DrivingSide::Right, 16.0, 0, 1);
        sim.step(&road, 5.0);
        assert!(sim.time <= 0.1);
        sim.controls.handbrake = 1.0;
        sim.run(&road, 2.0);
        assert!(sim.car.velocity.length() < 1e-9);
    }
}
