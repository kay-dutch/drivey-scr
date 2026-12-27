//! What flies over the City: a helicopter patrolling low along the
//! highway against the traffic, now and then slowing to hover and scan
//! the road, its rotor a turning blur, banked into the bends, its
//! searchlight sweeping ahead at night; and now and then an airliner
//! crossing high over the skyline, its navigation lights steady and its
//! beacon and strobes flashing.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use crate::mesh::MeshData;
use crate::road::Road;
use crate::shapes::{Mesh, range};

use super::{BEACON, Beam, STROBE, Way};

/// How many drawings of the helicopter's rotor there are, and how many a
/// second it runs through.
pub(super) const FRAMES: usize = 4;
const FRAME_RATE: f64 = 30.0;
/// The aircraft's tone: dark against the sky, like the towers.
const SHADE: f64 = 0.07;

/// The helicopter's patrol: right over the highway, where no rooftop
/// reaches (the towers stand back from it), swaying a little to either
/// side over `SWAY` metres of road, its bends barely rounded off.  Its
/// height keeps its rotor (1.75 m above it) under the City's clouds,
/// whose underside is 80 m up, and its skids over the tallest roofs,
/// 72 m: so nothing ever stands between it and the viewer.  Its speed.
const HELI_SWAY: f64 = 8.0;
const SWAY: f64 = 600.0;
const SMOOTH: f64 = 20.0;
const WAY_STEP: f64 = 5.0;
pub(super) const HELI_HEIGHT: f64 = 75.0;
const HELI_BOB: f64 = 1.0;
const HELI_SPEED: (f64, f64) = (20.0, 26.0);
/// How long it flies along between two hovers, how long it takes to slow
/// down and to speed up again, and how long it hovers, seconds; while
/// hovering it turns its nose (and its searchlight) up to `SCAN` radians
/// to one side and then the other.
const CRUISE: (f64, f64) = (40.0, 70.0);
const SLOW: f64 = 6.0;
const HOVER: (f64, f64) = (12.0, 20.0);
const SCAN: f64 = 0.6;
/// How far ahead and behind it looks to judge the bends it flies, metres,
/// and the most it banks for them.
const TURN_SPAN: f64 = 100.0;
const BANK_MAX: f64 = 0.4;
/// Its bank is the average of the bends' at this many points either side,
/// this many metres apart.
const BANK_SAMPLES: i32 = 3;
const BANK_STRETCH: f64 = 15.0;
/// Nose down while flying forward, radians.
const HELI_PITCH: f64 = 0.08;
const GRAVITY: f64 = 9.81;
/// Its main rotor's radius, metres.
const ROTOR: f64 = 5.5;
/// Its searchlight: well down ahead, fading out above the street.
const SEARCH_DIP: f64 = 0.75;
const SEARCH_LENGTH: f64 = 55.0;
const SEARCH_WIDTH: (f64, f64) = (0.25, 5.0);
const SEARCH_ALPHA: (f32, f32) = (0.3, 0.07);
const SEARCH_KNEE: f64 = 0.35;

/// The airliner: its length, height, speed, how far beyond the City it
/// comes from and goes to, how far off the City's centre its line
/// passes, and the quiet sky between two of them, seconds.
const LINER_LENGTH: f64 = 40.0;
const LINER_HEIGHT: (f64, f64) = (550.0, 800.0);
const LINER_SPEED: f64 = 75.0;
const LINER_BEYOND: f64 = 3500.0;
const LINER_ASIDE: f64 = 500.0;
const LINER_GAP: (f64, f64) = (30.0, 150.0);

/// The models: the helicopter's drawings, then the airliner.
pub(super) fn models() -> Vec<(MeshData, MeshData)> {
    (0..FRAMES)
        .map(|f| (helicopter(f).0, searchlight()))
        .chain(std::iter::once((airliner().0, MeshData::default())))
        .collect()
}

/// Each model's lamps in its own frame, with their colour or blinking
/// kind, and their size, metres.
pub(super) fn lamps() -> Vec<(Vec<(DVec3, u32)>, f32)> {
    (0..FRAMES)
        .map(|f| (helicopter(f).1, 2.0))
        .chain(std::iter::once((airliner().1, 9.0)))
        .collect()
}

/// The helicopter with its rotor at drawing `frame`, and its lamps.
fn helicopter(frame: usize) -> (MeshData, Vec<(DVec3, u32)>) {
    let mut m = Mesh::new(SHADE);
    // The cabin: a teardrop pod along +y.
    let profile = [
        (-2.6, 0.15),
        (-2.2, 0.7),
        (-1.2, 1.1),
        (0.2, 1.25),
        (1.4, 1.1),
        (2.2, 0.75),
        (2.7, 0.3),
        (2.85, 0.05),
    ];
    let sides = 12;
    let rings: Vec<Vec<DVec3>> = profile
        .iter()
        .map(|&(y, r)| {
            (0..sides)
                .map(|i| {
                    let a = f64::from(i) * TAU / f64::from(sides);
                    DVec3::new(a.cos() * r * 0.9, y, a.sin() * r * 1.05 - (y / 2.85) * 0.25)
                })
                .collect()
        })
        .collect();
    m.rings(&rings);
    // The tail boom, its fin and the tail rotor's disc.
    let tail = DVec3::new(0.0, -9.0, 0.7);
    m.tube(DVec3::new(0.0, -2.2, 0.35), tail, 0.28, 6, false);
    m.quad([
        tail + DVec3::new(0.0, 0.6, 0.0),
        tail + DVec3::new(0.0, -0.4, 0.0),
        tail + DVec3::new(0.0, -0.9, 1.6),
        tail + DVec3::new(0.0, -0.2, 1.6),
    ]);
    m.quad([
        tail + DVec3::new(-1.2, 0.2, 0.0),
        tail + DVec3::new(1.2, 0.2, 0.0),
        tail + DVec3::new(1.2, -0.4, 0.0),
        tail + DVec3::new(-1.2, -0.4, 0.0),
    ]);
    // Skids on struts.
    for x in [-1.05, 1.05] {
        m.tube(
            DVec3::new(x, -1.8, -1.75),
            DVec3::new(x, 2.1, -1.75),
            0.08,
            4,
            false,
        );
        for y in [-1.0, 1.0] {
            m.tube(
                DVec3::new(x * 0.6, y, -0.9),
                DVec3::new(x, y, -1.75),
                0.06,
                4,
                false,
            );
        }
    }
    // The rotor mast and its four blades, turned for this drawing.
    let hub = DVec3::new(0.0, 0.0, 1.75);
    m.tube(DVec3::new(0.0, 0.0, 1.0), hub, 0.15, 6, false);
    let turn = frame as f64 / FRAMES as f64 * PI / 2.0;
    for k in 0..4 {
        let a = turn + f64::from(k) * PI / 2.0;
        let along = DVec3::new(a.cos(), a.sin(), 0.0);
        let across = DVec3::new(-a.sin(), a.cos(), 0.0) * 0.16;
        let tip = hub + along * ROTOR + DVec3::Z * 0.05;
        m.quad([hub - across, hub + across, tip + across, tip - across]);
    }
    let lamps = vec![
        (DVec3::new(0.0, -1.0, 1.3), BEACON),
        (DVec3::new(0.0, 0.2, -1.35), BEACON),
        (DVec3::new(-1.15, 0.6, 0.0), 1),
        (DVec3::new(1.15, 0.6, 0.0), 2),
        (tail + DVec3::new(0.0, -0.9, 1.6), 0),
    ];
    (m.finish(), lamps)
}

/// The helicopter's searchlight, under its nose.
fn searchlight() -> MeshData {
    super::beam(&Beam {
        lamp: DVec3::new(0.0, 2.3, -1.0),
        dip: SEARCH_DIP,
        length: SEARCH_LENGTH,
        width: SEARCH_WIDTH,
        alpha: SEARCH_ALPHA,
        knee: SEARCH_KNEE,
    })
}

/// A twin-engined airliner along +y, and its lamps.
fn airliner() -> (MeshData, Vec<(DVec3, u32)>) {
    let mut m = Mesh::new(SHADE);
    let half = LINER_LENGTH / 2.0;
    let r = 2.0;
    // The fuselage: round, a blunt nose, the tail sweeping up.
    let profile = [
        (-half, 0.15, 1.3),
        (-half + 3.0, 0.5, 1.0),
        (-half + 9.0, 0.95, 0.35),
        (-half + 14.0, 1.0, 0.0),
        (half - 6.0, 1.0, 0.0),
        (half - 2.5, 0.8, -0.15),
        (half - 0.8, 0.45, -0.3),
        (half, 0.05, -0.35),
    ];
    let sides = 12;
    let rings: Vec<Vec<DVec3>> = profile
        .iter()
        .map(|&(y, k, z)| {
            (0..sides)
                .map(|i| {
                    let a = f64::from(i) * TAU / f64::from(sides);
                    DVec3::new(a.cos() * r * k, y, a.sin() * r * k + z * r)
                })
                .collect()
        })
        .collect();
    m.rings(&rings);
    // Swept wings, a little thick, slightly raised at the tips.
    let span = 17.5;
    let wing = |m: &mut Mesh, side: f64| {
        let root_front = DVec3::new(0.0, 2.5, -1.0);
        let root_back = DVec3::new(0.0, -4.5, -1.0);
        let tip_front = DVec3::new(side * span, -6.0, 0.2);
        let tip_back = DVec3::new(side * span, -8.0, 0.2);
        let t = DVec3::Z * 0.25;
        let top = [root_front + t, tip_front + t, tip_back + t, root_back + t];
        let bottom = [root_front - t, tip_front - t, tip_back - t, root_back - t];
        m.quad(top);
        m.quad(bottom);
        m.quad([top[0], top[1], bottom[1], bottom[0]]);
        m.quad([top[3], top[2], bottom[2], bottom[3]]);
        // The engine under it.
        let e = DVec3::new(side * 5.8, 1.0, -2.1);
        m.tube(e + DVec3::Y * 2.2, e - DVec3::Y * 2.2, 0.9, 10, false);
        m.tube(e, e + DVec3::new(0.0, -1.2, 0.9), 0.25, 4, false);
    };
    wing(&mut m, -1.0);
    wing(&mut m, 1.0);
    // The fin and the tailplane.
    let fin = DVec3::new(0.0, -half + 1.0, 2.2);
    m.quad([
        fin + DVec3::new(0.0, 5.5, -0.3),
        fin,
        fin + DVec3::new(0.0, -0.8, 6.0),
        fin + DVec3::new(0.0, 2.2, 6.0),
    ]);
    for side in [-1.0, 1.0] {
        let root = DVec3::new(0.0, -half + 2.5, 2.4);
        m.quad([
            root + DVec3::new(0.0, 3.0, 0.0),
            root + DVec3::new(side * 6.5, -1.0, 0.4),
            root + DVec3::new(side * 6.5, -2.2, 0.4),
            root + DVec3::new(0.0, -0.5, 0.0),
        ]);
    }
    let lamps = vec![
        (DVec3::new(-span, -6.6, 0.3), 1),
        (DVec3::new(span, -6.6, 0.3), 2),
        (DVec3::new(-span, -7.6, 0.3), STROBE),
        (DVec3::new(span, -7.6, 0.3), STROBE),
        (DVec3::new(0.0, -half - 0.2, 2.6), 0),
        (DVec3::new(0.0, 0.0, r + 0.1), BEACON),
        (DVec3::new(0.0, 0.0, -r - 0.1), BEACON),
    ];
    (m.finish(), lamps)
}

/// Where the City's aircraft are, from the time alone.
#[derive(Debug, Clone)]
pub(super) struct Skyline {
    /// The helicopter's patrol round the loop.
    way: Way,
    speed: f64,
    /// How far round its way it is at time 0, metres.
    start: f64,
    cruise: f64,
    hover: f64,
    /// Which way it looks first when it scans: +1 to the left.
    dir: f64,
    centre: DVec2,
    liner_seed: u64,
    liner_span: f64,
}

/// One aircraft's place: where, which way, how high, its roll and climb,
/// and which model.
pub(super) struct Place {
    pub(super) at: DVec2,
    pub(super) heading: f64,
    pub(super) height: f64,
    pub(super) roll: f64,
    pub(super) climb: f64,
    pub(super) model: usize,
}

impl Skyline {
    /// The aircraft over a City whose main road is `road`, centred on
    /// `centre` and reaching `reach` metres from it, the same for the
    /// same `seed`.
    pub(super) fn new(road: &Road, centre: DVec2, reach: f64, seed: u64) -> Skyline {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0x5C1E);
        let length = road.length().max(1.0);
        let n = ((length / WAY_STEP) as usize).max(16);
        let sway = rng.f64() * TAU;
        let raw: Vec<DVec2> = (0..n)
            .map(|i| {
                let t = i as f64 / n as f64;
                let k = (t * length / SWAY * TAU + sway).sin();
                road.point(t) + road.normal(t) * HELI_SWAY * k
            })
            .collect();
        let way = Way::new(&raw, ((SMOOTH / WAY_STEP) as usize).max(1));
        let start = rng.f64() * way.length();
        Skyline {
            way,
            speed: range(&mut rng, HELI_SPEED),
            start,
            cruise: range(&mut rng, CRUISE),
            hover: range(&mut rng, HOVER),
            dir: if rng.bool() { 1.0 } else { -1.0 },
            centre,
            liner_seed: rng.u64(..),
            liner_span: 2.0 * (reach + LINER_BEYOND),
        }
    }

    /// The bank for the bends of its way `s` metres round, flying
    /// backwards round it: left wing down (negative) for a left turn.
    fn way_bank(&self, s: f64) -> f64 {
        // Chords' headings, not the segments', so that it changes
        // smoothly from one segment to the next.
        // Averaged over a stretch either side, so that a sharp corner
        // rolls it in and out gently.
        let curve = |s: f64| {
            let here = self.way.place(s).0;
            let ahead = (self.way.place(s - TURN_SPAN / 2.0).0 - here).to_angle();
            let behind = (here - self.way.place(s + TURN_SPAN / 2.0).0).to_angle();
            2.0 * ((ahead - behind + PI).rem_euclid(TAU) - PI) / TURN_SPAN
        };
        let curve = (-BANK_SAMPLES..=BANK_SAMPLES)
            .map(|j| curve(s + f64::from(j) * BANK_STRETCH))
            .sum::<f64>()
            / f64::from(2 * BANK_SAMPLES + 1);
        let bank = (self.speed * self.speed * curve / GRAVITY).atan();
        -bank.clamp(-BANK_MAX, BANK_MAX)
    }

    /// How far back round its way the helicopter has come `r` seconds
    /// into one of its rounds (cruise, slow down, hover, speed up), and
    /// its speed then as a share of its cruising speed.
    fn flown(&self, r: f64) -> (f64, f64) {
        let (v, c, d) = (self.speed, self.cruise, SLOW);
        if r < c {
            (v * r, 1.0)
        } else if r < c + d {
            // Slowing: speed v (1 - smoothstep), whose integral is this.
            let u = (r - c) / d;
            (
                v * c + v * d * (u - u * u * u + u * u * u * u / 2.0),
                1.0 - smoothstep(u),
            )
        } else if r < c + d + self.hover {
            (v * c + v * d / 2.0, 0.0)
        } else {
            let u = ((r - c - d - self.hover) / d).min(1.0);
            (
                v * c + v * d / 2.0 + v * d * (u * u * u - u * u * u * u / 2.0),
                smoothstep(u),
            )
        }
    }

    /// The helicopter at `time`: backwards round its way at its speed for
    /// `cruise` seconds, then slowing to hover a while, turning to scan
    /// one side of the road and the other, then on again.
    fn helicopter(&self, time: f64) -> Place {
        let round = self.cruise + 2.0 * SLOW + self.hover;
        let k = (time / round).floor();
        let r = time - k * round;
        let per_round = self.flown(round).0;
        let (d, pace) = self.flown(r);
        let s = self.start - k * per_round - d;
        let (at, heading) = self.way.place(s);
        let hovering = r - self.cruise - SLOW;
        let scan = if (0.0..self.hover).contains(&hovering) {
            self.dir * SCAN * (TAU * hovering / self.hover).sin()
        } else {
            0.0
        };
        Place {
            at,
            heading: heading + scan,
            height: HELI_HEIGHT + HELI_BOB * (TAU * time / 23.0).sin(),
            roll: self.way_bank(s) * pace * pace,
            climb: -HELI_PITCH * pace,
            model: (time * FRAME_RATE) as usize % FRAMES,
        }
    }

    /// The airliner at `time`, if one is crossing: crossings follow each
    /// other with a quiet gap between, each on its own line and height.
    fn airliner(&self, time: f64) -> Option<Place> {
        let flight = self.liner_span / LINER_SPEED;
        let cycle = flight + LINER_GAP.1;
        let k = (time / cycle).floor();
        let mut rng = fastrand::Rng::with_seed(self.liner_seed ^ (k as i64 as u64));
        let gap = range(&mut rng, (0.0, LINER_GAP.1 - LINER_GAP.0));
        let angle = rng.f64() * TAU;
        let aside = range(&mut rng, (-LINER_ASIDE, LINER_ASIDE));
        let height = range(&mut rng, LINER_HEIGHT);
        let s = (time - k * cycle - gap) * LINER_SPEED;
        if !(0.0..self.liner_span).contains(&s) {
            return None;
        }
        let along = DVec2::from_angle(angle);
        let from = self.centre - along * self.liner_span / 2.0 + along.perp() * aside;
        Some(Place {
            at: from + along * s,
            heading: angle,
            height,
            roll: 0.0,
            climb: 0.0,
            model: FRAMES,
        })
    }

    /// Everything flying at `time`.
    pub(super) fn places(&self, time: f64) -> Vec<Place> {
        std::iter::once(self.helicopter(time))
            .chain(self.airliner(time))
            .collect()
    }
}

/// 0 below 0, 1 above 1, smoothly between.
fn smoothstep(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city() -> Road {
        let level =
            crate::level::Level::parse(include_str!("../../../../levels/City.html")).unwrap();
        level.model(1).unwrap().main_road().clone()
    }

    #[test]
    fn the_helicopter_patrols_over_the_highway_hovering_now_and_then() {
        let road = city();
        let sky = Skyline::new(&road, DVec2::ZERO, 900.0, 4);
        let line = crate::shapes::Line::new(&road);
        let mut last = sky.helicopter(0.0);
        let (mut still, mut left, mut right) = (0, false, false);
        let mut frames = std::collections::HashSet::new();
        for i in 1..30_000 {
            let t = f64::from(i) * 0.1;
            let now = sky.helicopter(t);
            let moved = now.at.distance(last.at);
            assert!(moved < 4.0, "jump at {t}");
            let turn = (now.heading - last.heading + PI).rem_euclid(TAU) - PI;
            assert!(turn.abs() < 0.05, "heading jumps by {turn} at {t}");
            assert!((now.roll - last.roll).abs() < 0.02, "roll jumps at {t}");
            assert!((now.climb - last.climb).abs() < 0.01, "pitch jumps at {t}");
            // Under the clouds, over the roofs, right over the road.
            assert!(now.height + 1.75 < 79.0 && now.height - 1.75 > 72.0);
            let off = line.distance(now.at);
            assert!(off < HELI_SWAY + 6.0, "{off} m off at {t}");
            if moved < 0.01 {
                still += 1;
                left |= turn > 0.0;
                right |= turn < 0.0;
            }
            frames.insert(now.model);
            last = now;
        }
        // It hovers some of the time, scanning both ways.
        assert!(still > 2_000 && left && right, "{still}");
        assert_eq!(frames.len(), FRAMES);
    }

    #[test]
    fn airliners_cross_high_now_and_then() {
        let sky = Skyline::new(&city(), DVec2::ZERO, 900.0, 7);
        let (mut shown, mut crossings, mut was) = (0, 0, false);
        let mut last: Option<DVec2> = None;
        for i in 0..36_000 {
            let t = f64::from(i) * 0.1;
            let liner = sky.airliner(t);
            if let Some(p) = &liner {
                shown += 1;
                assert!(p.height >= LINER_HEIGHT.0 && p.height <= LINER_HEIGHT.1);
                if let Some(q) = last {
                    assert!(p.at.distance(q) < LINER_SPEED * 0.2);
                }
                if !was {
                    crossings += 1;
                    // It comes in from far beyond the City.
                    assert!(p.at.length() > LINER_BEYOND, "{}", p.at.length());
                }
            }
            last = liner.as_ref().map(|p| p.at);
            was = liner.is_some();
        }
        // An hour: several crossings, and sky without one in between.
        assert!(crossings >= 8, "{crossings} crossings");
        assert!(shown < 36_000 * 9 / 10);
    }

    #[test]
    fn the_models_carry_their_lamps_and_the_helicopter_its_beam() {
        let models = models();
        let lamps = lamps();
        assert_eq!(models.len(), FRAMES + 1);
        assert_eq!(lamps.len(), FRAMES + 1);
        assert!(!models[0].1.vertices.is_empty() && models[FRAMES].1.vertices.is_empty());
        let low = models[0]
            .1
            .vertices
            .iter()
            .map(|v| v.pos[2])
            .fold(f32::MAX, f32::min);
        // It fades out well above the street.
        assert!(f64::from(low) > -(HELI_HEIGHT - 30.0), "{low}");
        // Port red, starboard green, a beacon; the airliner's strobes.
        assert!(lamps[0].0.iter().any(|&(p, c)| c == 1 && p.x < 0.0));
        assert!(lamps[0].0.iter().any(|&(p, c)| c == 2 && p.x > 0.0));
        assert!(lamps[0].0.iter().any(|&(_, c)| c == BEACON));
        assert_eq!(
            lamps[FRAMES]
                .0
                .iter()
                .filter(|&&(_, c)| c == STROBE)
                .count(),
            2
        );
        // The rotor turns from one drawing to the next.
        assert_ne!(models[0].0, models[1].0);
    }
}
