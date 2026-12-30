//! Weather: now and then clouds gather, rain or snow falls, and some rain
//! comes with lightning.
//!
//! *When* is a pure function of the clock: time is cut into [`WINDOW`]-long
//! windows, and each window's hash decides whether it holds a run, when,
//! how long and how windy.  Every screen and every level therefore agree
//! without sharing any state.
//!
//! *How the sky looks* is not a function of the clock: a level's
//! [`CloudField`] grows its clouds only where the camera is not looking.
//! They gather behind the car and come into view as the road turns, and
//! rain or snow starts once the sky is actually covered.

use glam::{DVec2, DVec3};

/// Seconds of one weather window; each holds at most one run.
pub const WINDOW: f64 = 900.0;
/// Chance that a window holds a run: about one every 10 to 15 minutes.
const RUN_CHANCE: f64 = 0.8;
/// Seconds over which the wanted cloud cover rises at the start of a run,
/// and falls at its end.
pub const GATHER: f64 = 150.0;
/// Shortest and longest rain or snow, seconds.
const FALL: (f64, f64) = (120.0, 240.0);
/// Seconds rain or snow takes to start or stop.
const EASE: f64 = 30.0;
/// Share of rain runs that are storms.
const STORM_CHANCE: f64 = 0.35;
/// Mean seconds between lightning strikes in a storm.
const STRIKE_EVERY: f64 = 10.0;
/// Seconds a cloud takes to grow or shrink, out of sight.
const GROW: f64 = 12.0;
/// A cloud may grow or shrink only while all of it lies within this angle
/// of straight behind the car (radians): narrow enough to stay out of the
/// side screens of a wraparound panorama.
const HIDDEN: f64 = 40.0 * std::f64::consts::PI / 180.0;
/// How far around the camera the clouds count toward the cover, metres.
const NEAR: f64 = 2500.0;
/// How much of a run's cloud cover gathers by day.
const DAY_COVER: f64 = 0.4;
/// How fast rain falls, m/s.
const RAIN_FALL: f64 = 11.0;
/// How fast snow falls, m/s: faster than real flakes, so it reads as
/// falling.
const SNOW_FALL: f64 = 2.5;
/// The most drops any kind has (a storm's).
const MOST_DROPS: usize = 1800;
/// The box of rain or snow that travels with the camera, metres.
const BOX: DVec3 = DVec3::new(50.0, 50.0, 20.0);
/// No drop or flake closer to the eye than this, metres: the car is dry
/// inside.
const DRY: f64 = 2.5;

/// What falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Rain under grey clouds.
    Rain,
    /// Rain under dark clouds, with lightning.
    Storm,
    /// Snow under pale clouds.
    Snow,
}

impl Kind {
    /// How much of the sky its clouds cover at most.
    pub fn max_cover(self) -> f64 {
        match self {
            Kind::Rain => 0.7,
            Kind::Storm => 1.0,
            Kind::Snow => 0.85,
        }
    }

    /// Drops or flakes at full strength: light rain and snow set a mood
    /// rather than hide the road; a storm pours a little harder.
    pub fn drops(self) -> usize {
        match self {
            Kind::Rain => 1000,
            Kind::Storm => MOST_DROPS,
            Kind::Snow => 700,
        }
    }
}

/// The shades of a level's weather clouds: one flat shade at a time.  At
/// night, the same in rain, storm and snow, darker than the sky and
/// lighter than the scenery; by day, light fair-weather clouds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudLook {
    /// The night shade.
    pub shade: f64,
    /// The day shade.
    pub day_shade: f64,
}

impl CloudLook {
    /// For a level whose sky is `sky_low` at the horizon and `sky_high`
    /// overhead and which has `own` clouds' shades (dark and light): see
    /// [`CloudLook::of`].
    fn for_sky(sky_low: f64, sky_high: f64, own: impl Fn(bool) -> Option<f64>) -> CloudLook {
        // The sky's shade a little above the horizon, as the sky dome
        // blends it (by the sine of the height).
        let low_sky = sky_low + (sky_high - sky_low) * 0.2;
        CloudLook {
            shade: own(true).unwrap_or((0.47 * low_sky).clamp(0.0, 0.4)),
            day_shade: own(false).unwrap_or(if low_sky < 0.85 { 0.95 } else { 0.7 }),
        }
    }

    /// For `level`: its own clouds' shade when they are dark (the City's),
    /// otherwise a bit under half its sky's shade 12° above the horizon,
    /// where the clouds mostly show, and at most 0.4 (0.25 on the
    /// Industrial Zone; none under a black sky, where only lightning shows
    /// them).
    ///
    /// By day: its own clouds' shade when they are light (the Train
    /// Tracks'), otherwise near the light end of the palette, or a little
    /// under it where the sky is already that light (Cliffside Beach).
    pub fn of(level: &crate::Level) -> CloudLook {
        let own = |dark: bool| {
            level.items.iter().find_map(|item| match item {
                crate::level::Item::Clouds(c) if (c.shade < 0.5) == dark => Some(c.shade),
                _ => None,
            })
        };
        CloudLook::for_sky(level.sky_low, level.sky_high, own)
    }
}

impl CloudLook {
    /// The same on every level, for the Cartoon look, whose sky is
    /// [`CARTOON_SKY`](crate::mesh::CARTOON_SKY) everywhere whatever the
    /// level's own.
    pub fn in_cartoon() -> CloudLook {
        let (low, high) = crate::mesh::CARTOON_SKY;
        CloudLook::for_sky(low, high, |_| None)
    }
}

/// A bolt's glow: how wide, metres, and how strong at its middle.
const BOLT_GLOW: f32 = 30.0;
const BOLT_GLOW_ALPHA: f32 = 0.45;

/// Height of the lowest clouds, metres: where lightning starts.
const CLOUD_BASE: f64 = 200.0;

/// One run of weather: clouds gather from `start`, rain or snow is planned
/// from `fall_start` to `fall_end`, and the sky is clear again by `end`
/// (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// What falls.
    pub kind: Kind,
    /// Clouds start to gather.
    pub start: f64,
    /// Rain or snow may start (once the clouds are there).
    pub fall_start: f64,
    /// Rain or snow stops and the clouds start to go.
    pub fall_end: f64,
    /// The clouds are gone.
    pub end: f64,
    /// Horizontal wind, metres a second.
    pub wind: DVec2,
}

impl Run {
    /// The cloud cover wanted at `t`, 0..[`Kind::max_cover`].
    pub fn cover(&self, t: f64) -> f64 {
        let up = smoothstep(self.start, self.fall_start, t);
        let down = 1.0 - smoothstep(self.fall_end, self.end, t);
        up.min(down) * self.kind.max_cover()
    }

    /// How much rain or snow is planned at `t`, 0..1, eased in and out.
    pub fn falling(&self, t: f64) -> f64 {
        smoothstep(self.fall_start, self.fall_start + EASE, t)
            .min(1.0 - smoothstep(self.fall_end - EASE, self.fall_end, t))
    }
}

/// The run going on at `unix`, if any; `cold` makes it snow.
pub fn run_at(unix: f64, cold: bool) -> Option<Run> {
    let window = (unix / WINDOW).floor();
    let h = hash(window as i64 as u64 ^ 0x5EA7_4E12);
    if unit(h, 0) >= RUN_CHANCE {
        return None;
    }
    let fall = FALL.0 + (FALL.1 - FALL.0) * unit(h, 1);
    let total = 2.0 * GATHER + fall;
    let start = window * WINDOW + unit(h, 2) * (WINDOW - total);
    let kind = if cold {
        Kind::Snow
    } else if unit(h, 3) < STORM_CHANCE {
        Kind::Storm
    } else {
        Kind::Rain
    };
    let angle = unit(h, 4) * std::f64::consts::TAU;
    let run = Run {
        kind,
        start,
        fall_start: start + GATHER,
        fall_end: start + GATHER + fall,
        end: start + total,
        wind: DVec2::from_angle(angle) * (1.0 + 4.0 * unit(h, 5)),
    };
    (start..run.end).contains(&unix).then_some(run)
}

/// Whether the days around Christmas and New Year, 15 December to
/// 7 January, when it may snow a little further from the poles.
pub fn festive(month: u32, day: u32) -> bool {
    (month == 12 && day >= 15) || (month == 1 && day <= 7)
}

/// Whether weather on (`month`, `day`) at latitude `lat` (degrees) falls
/// as snow: in a cold place's winter, judged by latitude and season (no
/// forecast is ever fetched), and in the festive days from 35° north on
/// (in the south they fall in summer).  Never nearer the equator than
/// 35°, north or south.
pub fn snows(lat: f64, month: u32, day: u32) -> bool {
    if lat.abs() < 35.0 {
        return false;
    }
    if lat > 0.0 && festive(month, day) {
        return true;
    }
    // The southern hemisphere's seasons, six months on.
    let month = if lat >= 0.0 {
        month
    } else {
        (month + 5) % 12 + 1
    };
    let lat = lat.abs();
    match month {
        12 | 1 | 2 => lat >= 40.0,
        11 | 3 => lat >= 50.0,
        10 | 4 => lat >= 60.0,
        _ => lat >= 72.0,
    }
}

/// How bright a lightning flash is at `t`, 0..1, and the strike's seed
/// (for its bolt), during the falling part of a storm.
pub fn strike(run: &Run, t: f64) -> Option<(f64, u64)> {
    if run.kind != Kind::Storm || run.falling(t) < 0.6 {
        return None;
    }
    let second = t.floor();
    // A flash lasts under a second and may start late in its second.
    [second - 1.0, second]
        .into_iter()
        .filter_map(|s| {
            let h = hash(s as i64 as u64 ^ 0xB017_7EED);
            if unit(h, 0) >= 1.0 / STRIKE_EVERY {
                return None;
            }
            let x = t - s - 0.4 * unit(h, 1);
            (0.0..0.9).contains(&x).then(|| (pulses(x), h))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
}

/// A strike's light over time: a bright flash and two fainter after it.
fn pulses(x: f64) -> f64 {
    let pulse = |at: f64, height: f64, decay: f64| {
        if x >= at {
            height * (-(x - at) / decay).exp()
        } else {
            0.0
        }
    };
    (pulse(0.0, 1.0, 0.04) + pulse(0.16, 0.75, 0.06) + pulse(0.34, 0.4, 0.08)).min(1.0)
}

/// A lightning bolt for strike `seed`, as line segments: from the cloud
/// base down to the ground, 0.5 to 1.2 km away, within 29° of `heading`
/// so it is seen, jagged, with one branch.
pub fn bolt(seed: u64, eye: DVec2, heading: f64, base: f64) -> Vec<(DVec3, DVec3)> {
    let yaw = heading + (unit(seed, 2) - 0.5) * 1.0;
    let distance = 500.0 + 700.0 * unit(seed, 3);
    let dir = DVec2::from_angle(yaw);
    let across = dir.perp();
    let top = eye + dir * distance;
    let jag = |k: u64| unit(seed, 10 + k) - 0.5;
    let mut segments = Vec::new();
    let steps = 12u64;
    let mut at = top.extend(base);
    let mut branch_from = at;
    for i in 0..steps {
        let z = base * (1.0 - (i + 1) as f64 / steps as f64);
        let side = across * jag(i) * 30.0 + dir * jag(i + 40) * 15.0;
        let next = (at.truncate() + side).extend(z);
        segments.push((at, next));
        if i == 3 {
            branch_from = next;
        }
        at = next;
    }
    let mut at = branch_from;
    let out = across * if jag(80) > 0.0 { 1.0 } else { -1.0 };
    for i in 0..5u64 {
        let next = (at.truncate() + out * (14.0 + 10.0 * jag(90 + i)) + dir * jag(100 + i) * 10.0)
            .extend(at.z - base / steps as f64 * 0.8);
        segments.push((at, next));
        at = next;
    }
    segments
}

/// A cloud as the renderer draws it: a flat disc seen from below.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CloudDisc {
    /// Centre, world coordinates, z up.
    pub center: [f32; 3],
    /// Radius, metres.
    pub radius: f32,
    /// Shade through the palette.
    pub shade: f32,
}

/// A line the renderer draws with round ends: a rain streak, a snowflake
/// (its two ends close together) or a piece of a lightning bolt.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Streak {
    /// One end, world coordinates.
    pub a: [f32; 3],
    /// Width, metres.
    pub size: f32,
    /// The other end.
    pub b: [f32; 3],
    /// Shade through the palette.
    pub shade: f32,
    /// Opacity.
    pub alpha: f32,
    /// Never thinner than this many pixels (fainter instead).
    pub min_pixels: f32,
    /// Width at `b`, metres (`size` is the width at `a`).
    pub size_b: f32,
    /// Opacity at `b` (`alpha` is the opacity at `a`).
    pub alpha_b: f32,
    /// How soft the edge is: 0 a one-pixel edge and round ends, 1 fading
    /// across the whole half width, with flat ends so strokes can join.
    pub soft: f32,
}

impl Streak {
    /// An even line from `a` to `b`, `size` metres wide, with a crisp
    /// edge and round ends.
    pub fn line(
        a: [f32; 3],
        b: [f32; 3],
        size: f32,
        shade: f32,
        alpha: f32,
        min_pixels: f32,
    ) -> Streak {
        Streak {
            a,
            size,
            b,
            shade,
            alpha,
            min_pixels,
            size_b: size,
            alpha_b: alpha,
            soft: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
struct Puff {
    center: DVec3,
    radius: f64,
    /// Smaller circles overlapping the main one, so no cloud is a lone
    /// disc (which could pass for a moon): offset from `center`, radius.
    /// A zero radius is none.
    buddies: [(DVec3, f64); 2],
    /// The radius of a circle round the whole cloud, about `center`.
    reach: f64,
    /// The cover above which this cloud is wanted.
    threshold: f64,
    /// 0..1, how far grown.
    grown: f64,
    /// Its shade, taken from the weather when it started to grow.
    shade: f64,
}

/// A level's weather clouds: flat discs scattered over the level, each
/// wanted above its own cover threshold, each growing or shrinking only
/// while out of sight.
#[derive(Debug, Clone)]
pub struct CloudField {
    puffs: Vec<Puff>,
}

impl CloudField {
    /// Clouds over a level whose roads lie within `reach` metres of
    /// `center`, and well past them.
    pub fn new(center: DVec2, reach: f64, seed: u64) -> CloudField {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0xC10D);
        let reach = reach + 1500.0;
        // Discs of about 230 m that all together cover about 85% of the sky.
        let count = ((1.8 * reach * reach / (230.0 * 230.0)) as usize).clamp(100, 1200);
        let puffs = (0..count)
            .map(|_| {
                let r = reach * rng.f64().sqrt();
                let at = center + DVec2::from_angle(rng.f64() * std::f64::consts::TAU) * r;
                let radius = 160.0 + 140.0 * rng.f64();
                // One smaller circle always, a third often, each poking out
                // of the main one, a few metres lower so none fight.
                let third = rng.f64() < 0.4;
                let mut buddy = |k: f64| {
                    let size = radius * (0.45 + 0.3 * rng.f64());
                    let off = DVec2::from_angle(rng.f64() * std::f64::consts::TAU)
                        * radius
                        * (0.6 + 0.3 * rng.f64());
                    (off.extend(-3.0 * k), size)
                };
                let first = buddy(1.0);
                let second = if third {
                    buddy(2.0)
                } else {
                    (DVec3::ZERO, 0.0)
                };
                let buddies = [first, second];
                let reach = buddies
                    .iter()
                    .map(|(off, size)| off.truncate().length() + size)
                    .fold(radius, f64::max);
                Puff {
                    center: at.extend(CLOUD_BASE + 120.0 * rng.f64()),
                    radius,
                    buddies,
                    reach,
                    threshold: rng.f64(),
                    grown: 0.0,
                    shade: 0.0,
                }
            })
            .collect();
        CloudField { puffs }
    }

    /// Grow every cloud wanted at `cover` at once, the rest gone (a level
    /// opening: the change of level hides it).
    fn set(&mut self, cover: f64, shade: f64) {
        for p in &mut self.puffs {
            p.grown = if p.threshold < cover { 1.0 } else { 0.0 };
            p.shade = shade;
        }
    }

    /// Move each cloud toward being wanted at `cover`, but only while out
    /// of sight from `eye` facing `heading`.
    fn step(&mut self, dt: f64, cover: f64, shade: f64, eye: DVec2, heading: f64) {
        let rate = dt / GROW;
        let back = -DVec2::from_angle(heading);
        for p in &mut self.puffs {
            let want = if p.threshold < cover { 1.0 } else { 0.0 };
            if p.grown == want || !hidden(p.center.truncate(), p.reach, eye, back) {
                continue;
            }
            if p.grown == 0.0 {
                p.shade = shade;
            }
            p.grown = if want > p.grown {
                (p.grown + rate).min(1.0)
            } else {
                (p.grown - rate).max(0.0)
            };
        }
    }

    /// How much of the sky near `eye` the clouds cover, 0..1.
    fn cover_near(&self, eye: DVec2) -> f64 {
        let (sum, n) = self
            .puffs
            .iter()
            .filter(|p| p.center.truncate().distance(eye) < NEAR)
            .fold((0.0, 0usize), |(s, n), p| (s + p.grown, n + 1));
        if n == 0 { 0.0 } else { sum / n as f64 }
    }

    /// The grown clouds' circles, for drawing.
    fn discs(&self, out: &mut Vec<CloudDisc>) {
        out.clear();
        for p in self.puffs.iter().filter(|p| p.grown > 0.0) {
            let g = p.grown * (2.0 - p.grown);
            let circles = std::iter::once((DVec3::ZERO, p.radius)).chain(p.buddies);
            out.extend(
                circles
                    .filter(|&(_, size)| size > 0.0)
                    .map(|(off, size)| CloudDisc {
                        center: (p.center + off * g).as_vec3().to_array(),
                        radius: (size * g) as f32,
                        shade: p.shade as f32,
                    }),
            );
        }
    }
}

/// Whether a disc at `center` of `radius` lies wholly within [`HIDDEN`] of
/// straight `back` from `eye`.
fn hidden(center: DVec2, radius: f64, eye: DVec2, back: DVec2) -> bool {
    let d = center - eye;
    let distance = d.length();
    if distance <= radius * 1.05 {
        return false;
    }
    let off = (d.dot(back) / distance).clamp(-1.0, 1.0).acos();
    off + (radius / distance).asin() < HIDDEN
}

/// Whether `level` is a road under an open sky, which has weather and
/// takes the Cartoon look's colours (not the tunnel, the matrix, or the
/// levels in space and in a tube).
pub fn suits(level: &crate::Level) -> bool {
    !level.cockpit
        && level.lane_width > 0.0
        && !matches!(level.name.as_str(), "The Tunnel" | "Central Systems Matrix")
}

/// Weather wanted regardless of the clock, for checking it by eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forced {
    /// Never any.
    Clear,
    /// That kind, fully set in, all the time.
    Kind(Kind),
    /// A storm caught at the brightest moment of a strike.
    Lightning,
    /// A clear sky with a meteor ahead every 4 seconds.
    Meteor,
    /// A clear sky with a comet ahead at the start, fixed among the stars.
    Comet,
}

/// The weather over one level: the schedule, its clouds, and this
/// frame's rain or snow and light.
#[derive(Debug, Clone)]
pub struct Weather {
    field: CloudField,
    cold: bool,
    forced: Option<Forced>,
    /// How its clouds look.
    look: CloudLook,
    /// Latitude and longitude, degrees: where the sun is judged from.
    place: (f64, f64),
    /// Unix seconds now.
    time: f64,
    /// The moment the sun is held at (a chosen time of day), if any.
    sun_time: Option<f64>,
    /// The kind of the last run seen, which its clouds keep after it.
    kind: Kind,
    wind: DVec2,
    /// How far the falling drops or flakes have moved, metres: the sum of
    /// their velocity over time, so a change of wind or of heading never
    /// makes them jump.
    drift: DVec3,
    /// Each drop's or flake's place in the box (0..1 each way) and phase.
    seeds: Vec<[f64; 4]>,
    /// The stars above the horizon, as placed at `sky_time`.
    sky: Vec<crate::night_sky::SkyStar>,
    sky_time: f64,
    /// The heading a forced comet was placed by, on the first frame: it
    /// then stays put among the stars, as a real one does.
    comet_heading: Option<f64>,
    /// This frame's stars (and a comet's head), for the star pipeline.
    pub stars: Vec<crate::mesh::Star>,
    /// The clouds to draw.
    pub discs: Vec<CloudDisc>,
    /// The rain or snow, and any lightning bolt, to draw.
    pub streaks: Vec<Streak>,
    /// How grey the sky is, 0..1.
    pub overcast: f32,
    /// Whether the grey is snow's pale one.
    pub snowy: bool,
    /// Lightning's light, 0..1.
    pub flash: f32,
}

impl Weather {
    /// The weather over a level whose roads lie within `reach` metres of
    /// `center`, its clouds looking like `look`, at `unix` seconds, the sun
    /// judged from `place` (latitude, longitude); `cold` makes it snow.
    /// The clouds a run wants now are there from the start.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        center: DVec2,
        reach: f64,
        look: CloudLook,
        seed: u64,
        unix: f64,
        place: (f64, f64),
        cold: bool,
        forced: Option<Forced>,
    ) -> Weather {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0x5A0F);
        let mut w = Weather {
            field: CloudField::new(center, reach, seed),
            cold,
            forced,
            look,
            place,
            time: unix,
            sun_time: None,
            kind: Kind::Rain,
            wind: DVec2::ZERO,
            drift: DVec3::ZERO,
            seeds: (0..MOST_DROPS)
                .map(|_| [rng.f64(), rng.f64(), rng.f64(), rng.f64() * 100.0])
                .collect(),
            sky: crate::night_sky::stars(unix, place.0, place.1),
            sky_time: unix,
            comet_heading: None,
            stars: Vec::new(),
            discs: Vec::new(),
            streaks: Vec::new(),
            overcast: 0.0,
            snowy: false,
            flash: 0.0,
        };
        let run = w.run();
        if let Some(r) = run {
            w.kind = r.kind;
        }
        let shade = w.cloud_shade();
        let cover = run.map_or(0.0, |r| r.cover(unix)) * w.cover_by_light();
        w.field.set(cover, shade);
        w
    }

    /// Judge day and night by the sun at `moment` (unix seconds) from now
    /// on, or by the real sun for `None`; the clouds a run wants are there
    /// at once.
    pub fn hold_sun(&mut self, moment: Option<f64>) {
        self.sun_time = moment;
        let cover = self.run().map_or(0.0, |r| r.cover(self.time)) * self.cover_by_light();
        let shade = self.cloud_shade();
        self.field.set(cover, shade);
    }

    /// How much of night it is, 0 by day to 1 once the sun is 6° under the
    /// horizon: rain and snow come only at night, like in a story.
    pub fn night(&self) -> f64 {
        let t = self.sun_time.unwrap_or(self.time);
        let sun = crate::sun::position(t, self.place.0, self.place.1);
        1.0 - smoothstep(-6.0, 0.0, sun.elevation)
    }

    /// Whether the sky suits pleasure craft (yachts, hot-air balloons, a
    /// blimp): not from the moment a run's clouds start to gather at night
    /// until its rain or snow stops. A run by day brings only fair-weather
    /// clouds, which they fly and sail under.
    pub fn fair(&self) -> bool {
        self.run()
            .is_none_or(|r| self.time >= r.fall_end || self.night() < 0.5)
    }

    /// How much of a run's cover gathers: all of it at night, a blue sky
    /// with a few fair-weather clouds by day.
    fn cover_by_light(&self) -> f64 {
        DAY_COVER + (1.0 - DAY_COVER) * self.night()
    }

    /// The shade clouds starting to grow now take: light by day, the
    /// level's dark one at night.
    fn cloud_shade(&self) -> f64 {
        let night = self.night();
        self.look.day_shade + (self.look.shade - self.look.day_shade) * night
    }

    /// The run now, the clock's or the forced one.
    fn run(&self) -> Option<Run> {
        match self.forced {
            None => run_at(self.time, self.cold),
            Some(Forced::Clear | Forced::Meteor | Forced::Comet) => None,
            Some(f) => {
                let kind = match f {
                    Forced::Kind(k) => k,
                    _ => Kind::Storm,
                };
                Some(Run {
                    kind,
                    start: f64::MIN,
                    fall_start: f64::MIN / 2.0,
                    fall_end: f64::MAX / 2.0,
                    end: f64::MAX,
                    wind: DVec2::new(2.0, 1.0),
                })
            }
        }
    }

    /// Advance by `dt` seconds, with the eye at `eye` facing `heading` in a
    /// car moving at `velocity`, and make this frame's clouds, rain or
    /// snow, and light.
    pub fn step(&mut self, dt: f64, eye: DVec3, heading: f64, velocity: DVec2) {
        self.time += dt;
        let t = self.time;
        let run = self.run();
        if let Some(r) = run {
            self.kind = r.kind;
            self.wind = r.wind;
        }
        let cover = run.map_or(0.0, |r| r.cover(t)) * self.cover_by_light();
        let shade = self.cloud_shade();
        self.field.step(dt, cover, shade, eye.truncate(), heading);
        let near = self.field.cover_near(eye.truncate());
        let night = self.night();
        let falling = run.map_or(0.0, |r| {
            r.falling(t) * smoothstep(0.55, 0.85, near / r.kind.max_cover()) * night
        });
        // Day clouds are fair-weather ones: the scene keeps its colours.
        self.overcast = (near * night) as f32;
        self.snowy = self.kind == Kind::Snow;
        let strike = match (self.forced, run) {
            (Some(Forced::Lightning), _) => Some((1.0, 7)),
            (_, Some(r)) if night > 0.5 => strike(&r, t),
            _ => None,
        };
        self.flash = strike.map_or(0.0, |s| s.0) as f32;
        self.field.discs(&mut self.discs);
        self.streaks.clear();
        self.drift += self.fall_velocity() * dt;
        self.fall(falling, eye, heading, velocity);
        // Stars, meteors and a comet in a clear night sky.
        let clear = 1.0 - smoothstep(0.05, 0.4, near);
        // The real stars turn a quarter of a degree a minute: placing
        // them again every few seconds is plenty.
        if night > 0.0 && (t - self.sky_time).abs() > 5.0 {
            self.sky = crate::night_sky::stars(t, self.place.0, self.place.1);
            self.sky_time = t;
        }
        let show = match self.forced {
            Some(Forced::Meteor) => Some((crate::night_sky::Show::Meteor, heading)),
            Some(Forced::Comet) => Some((
                crate::night_sky::Show::Comet,
                *self.comet_heading.get_or_insert(heading),
            )),
            _ => None,
        };
        crate::night_sky::draw(
            &self.sky,
            eye,
            t,
            self.place.1,
            night * night * clear,
            show,
            &mut self.stars,
            &mut self.streaks,
        );
        if let Some((flash, seed)) = strike
            && flash > 0.12
        {
            // A soft glow round a near-white core, fading out across its
            // width: light, never outlined.
            let alpha = (flash * 1.5).min(1.0) as f32;
            let segments = bolt(seed, eye.truncate(), heading, CLOUD_BASE);
            for (size, shade, glow, min_pixels, soft) in [
                (BOLT_GLOW, 1.5, BOLT_GLOW_ALPHA, 12.0, 1.0),
                (4.0, 1.9, 1.0, 2.0, 0.0),
            ] {
                self.streaks.extend(segments.iter().map(|&(a, b)| Streak {
                    soft,
                    ..Streak::line(
                        a.as_vec3().to_array(),
                        b.as_vec3().to_array(),
                        size,
                        shade,
                        alpha * glow,
                        min_pixels,
                    )
                }));
            }
        }
    }

    /// How fast the drops or flakes move through the world, m/s.
    ///
    /// Rain falls fast in the run's wind; snow falls slowly, straight down.
    fn fall_velocity(&self) -> DVec3 {
        if self.kind == Kind::Snow {
            DVec3::new(0.0, 0.0, -SNOW_FALL)
        } else {
            self.wind.extend(-RAIN_FALL)
        }
    }

    /// Rain drops or snowflakes, `amount` of the full number, in a box
    /// travelling with the eye.
    fn fall(&mut self, amount: f64, eye: DVec3, heading: f64, car_velocity: DVec2) {
        if amount <= 0.0 {
            return;
        }
        let snow = self.kind == Kind::Snow;
        let count = self.kind.drops();
        let (smear, shade, alpha, size, min_pixels) = if snow {
            (0.015, 0.97, 0.85, 0.04, 1.6)
        } else {
            (0.045, 1.0, 0.55, 0.02, 1.2)
        };
        // A streak is the drop's path over a moment, as seen from the car.
        let seen = self.fall_velocity() - car_velocity.extend(0.0);
        let forward = DVec2::from_angle(heading);
        let corner = eye + (forward * 15.0).extend(5.0) - BOX / 2.0;
        let t = self.time;
        let n = (count as f64 * amount) as usize;
        for &[x, y, z, phase] in self.seeds.iter().take(n) {
            let start = DVec3::new(x, y, z) * BOX;
            let mut at = (start + self.drift - corner).rem_euclid(BOX) + corner;
            if snow {
                // Flakes drift a little as they fall.
                at += DVec3::new(
                    (t * 0.7 + phase).sin() * 0.6,
                    (t * 0.5 + phase * 1.3).cos() * 0.6,
                    0.0,
                );
            }
            if at.distance(eye) < DRY {
                continue;
            }
            let tail = at - seen * smear;
            self.streaks.push(Streak::line(
                at.as_vec3().to_array(),
                tail.as_vec3().to_array(),
                size,
                shade,
                alpha,
                min_pixels,
            ));
        }
    }
}

pub(crate) fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// SplitMix64.
fn hash(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The `k`th uniform number 0..1 drawn from hash `h`.
fn unit(h: u64, k: u64) -> f64 {
    (hash(h.wrapping_add(k.wrapping_mul(0x9E37_79B9_7F4A_7C15))) >> 11) as f64 / (1u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 March 2026, 00:00 UTC.
    const DAY: f64 = 1_772_323_200.0;

    /// Rain clouds as on an open level.
    const LOOK: CloudLook = CloudLook {
        shade: 0.3,
        day_shade: 0.95,
    };

    /// The rain drops and snowflakes among `w`'s streaks (not a meteor's
    /// or a comet's, which are metres wide).
    fn drops(w: &Weather) -> usize {
        w.streaks.iter().filter(|s| s.size < 1.0).count()
    }

    /// A place on the equator where it is local midnight at `t`.
    fn midnight(t: f64) -> (f64, f64) {
        let utc_hours = (t / 3600.0).rem_euclid(24.0);
        (0.0, -utc_hours * 15.0)
    }

    #[test]
    fn pleasure_craft_keep_away_from_a_night_run_until_it_falls_no_more() {
        let night = |t| Weather::new(DVec2::ZERO, 1500.0, LOOK, 3, t, midnight(t), false, None);
        let (mut runs, mut checked) = (0, 0);
        for k in 0..7 * 96 {
            let mid = DAY + (f64::from(k) + 0.5) * WINDOW;
            let Some(r) = (0..30)
                .map(|i| mid - WINDOW / 2.0 + f64::from(i) * WINDOW / 30.0)
                .find_map(|t| run_at(t, false))
            else {
                continue;
            };
            runs += 1;
            for (t, fair) in [
                (r.start - 1.0, run_at(r.start - 1.0, false).is_none()),
                (r.start + 1.0, false),
                (r.fall_start + 10.0, false),
                (r.fall_end - 1.0, false),
                (r.fall_end + 1.0, true),
                (r.end + 1.0, run_at(r.end + 1.0, false).is_none()),
            ] {
                if run_at(t, false).is_some_and(|now| now != r) {
                    continue;
                }
                assert_eq!(night(t).fair(), fair, "{t} in {r:?}");
                checked += 1;
            }
            // By day the same run is only fair-weather clouds.
            let t = r.fall_start + 10.0;
            let noon = (0.0, midnight(t).1 + 180.0);
            let day = Weather::new(DVec2::ZERO, 1500.0, LOOK, 3, t, noon, false, None);
            assert!(day.fair());
        }
        assert!(runs > 100 && checked > 500, "{runs} runs, {checked} checks");
        let forced = |f| Weather::new(DVec2::ZERO, 1500.0, LOOK, 3, DAY, midnight(DAY), false, f);
        assert!(!forced(Some(Forced::Kind(Kind::Rain))).fair());
        assert!(forced(Some(Forced::Clear)).fair());
    }

    #[test]
    fn runs_come_now_and_then_and_fit_their_windows() {
        let windows = 30 * 96; // a month
        let mut runs = 0;
        for k in 0..windows {
            let start = DAY + f64::from(k) * WINDOW;
            // The run of this window, sampled across it.
            let found = (0..90)
                .filter_map(|i| run_at(start + f64::from(i) * 10.0, false))
                .next();
            if let Some(r) = found {
                runs += 1;
                assert!(r.start >= start && r.end <= start + WINDOW);
                assert!(r.start < r.fall_start && r.fall_start < r.fall_end && r.fall_end < r.end);
                let fall = r.fall_end - r.fall_start;
                assert!((FALL.0..=FALL.1).contains(&fall));
                assert!(r.wind.length() <= 5.0);
                assert_ne!(r.kind, Kind::Snow);
                assert_eq!(run_at(r.start - 1.0, false), None);
                assert_eq!(run_at(r.end + 1.0, false), None);
            }
        }
        let share = f64::from(runs) / f64::from(windows);
        assert!((0.75..0.85).contains(&share), "{share}");
        // Storms are some of the rain, and cold places get snow instead.
        let kinds: Vec<Kind> = (0..windows)
            .filter_map(|k| {
                let start = DAY + f64::from(k) * WINDOW;
                (0..90).find_map(|i| run_at(start + f64::from(i) * 10.0, false))
            })
            .map(|r| r.kind)
            .collect();
        let storms = kinds.iter().filter(|&&k| k == Kind::Storm).count() as f64;
        assert!((0.25..0.45).contains(&(storms / kinds.len() as f64)));
        let t = (0..10_000)
            .map(|i| DAY + f64::from(i) * 60.0)
            .find(|&t| run_at(t, false).is_some())
            .unwrap();
        assert_eq!(run_at(t, true).unwrap().kind, Kind::Snow);
    }

    #[test]
    fn cover_and_falling_ease_in_and_out() {
        let r = Run {
            kind: Kind::Rain,
            start: 0.0,
            fall_start: GATHER,
            fall_end: GATHER + 200.0,
            end: 2.0 * GATHER + 200.0,
            wind: DVec2::ZERO,
        };
        assert_eq!(r.cover(0.0), 0.0);
        assert_eq!(r.cover(GATHER + 100.0), Kind::Rain.max_cover());
        assert_eq!(r.cover(r.end), 0.0);
        assert_eq!(r.falling(GATHER), 0.0);
        assert_eq!(r.falling(GATHER + 100.0), 1.0);
        assert_eq!(r.falling(r.fall_end), 0.0);
        for i in 0..4000 {
            let t = f64::from(i) * 0.125;
            assert!((r.cover(t + 0.125) - r.cover(t)).abs() < 0.01);
            assert!((r.falling(t + 0.125) - r.falling(t)).abs() < 0.01);
        }
    }

    #[test]
    fn snow_by_latitude_season_and_the_festive_days() {
        // At 50° in either hemisphere's winter; not at 30°.
        assert!(snows(50.0, 1, 20));
        assert!(snows(-50.0, 7, 10));
        assert!(!snows(30.0, 1, 20));
        assert!(!snows(-30.0, 7, 10));
        // Not in summer, except near the poles.
        assert!(!snows(50.0, 7, 10));
        assert!(snows(78.0, 7, 10));
        // From 35° north on from 15 December to 7 January, not in the
        // south's summer, and never under 35° or on the equator.
        assert!(snows(36.0, 12, 15) && !snows(-50.0, 12, 25) && !snows(-50.0, 1, 7));
        assert!(!snows(36.0, 12, 14) && !snows(36.0, 1, 8));
        assert!(!snows(34.0, 12, 25) && !snows(0.0, 1, 1) && !snows(-34.0, 12, 25));
    }

    #[test]
    fn lightning_only_in_storms_about_every_ten_seconds() {
        let storm = Run {
            kind: Kind::Storm,
            start: DAY,
            fall_start: DAY + 100.0,
            fall_end: DAY + 100_000.0,
            end: DAY + 100_200.0,
            wind: DVec2::ZERO,
        };
        let rain = Run {
            kind: Kind::Rain,
            ..storm
        };
        // Strikes: where the light starts after none, seen in 1/60 s steps.
        let mut strikes = 0;
        let mut was = 0.0;
        for i in 0..(3600 * 60) {
            let t = DAY + 200.0 + f64::from(i) / 60.0;
            assert_eq!(strike(&rain, t), None);
            let now = strike(&storm, t).map_or(0.0, |s| s.0);
            assert!((0.0..=1.0).contains(&now));
            if now > 0.0 && was == 0.0 {
                strikes += 1;
            }
            was = now;
        }
        assert!((250..470).contains(&strikes), "{strikes}");
        // Not before the rain has set in.
        assert_eq!(strike(&storm, DAY + 50.0), None);
    }

    #[test]
    fn bolts_reach_the_ground_ahead() {
        for seed in 0..50 {
            let segments = bolt(hash(seed), DVec2::ZERO, 0.0, 210.0);
            assert_eq!(segments.len(), 17);
            assert_eq!(segments[0].0.z, 210.0);
            assert!(segments[11].1.z.abs() < 1e-9);
            let top = segments[0].0.truncate();
            assert!((500.0..1200.0).contains(&top.length()));
            assert!(top.y.atan2(top.x).abs() <= 0.5 + 1e-9);
        }
    }

    #[test]
    fn clouds_grow_only_behind_the_car() {
        let mut field = CloudField::new(DVec2::ZERO, 2000.0, 1);
        for _ in 0..600 {
            field.step(0.1, 1.0, 0.2, DVec2::ZERO, 0.0);
        }
        let (mut ahead, mut behind) = (0, 0);
        for p in &field.puffs {
            let d = p.center.truncate();
            let off = (d.dot(-DVec2::X) / d.length()).acos();
            if d.x > 0.0 {
                assert_eq!(p.grown, 0.0, "a cloud grew in sight");
            }
            // The whole cluster, its smaller circles too.
            if off + (p.reach / d.length()).asin() < HIDDEN && d.length() > p.reach * 1.05 {
                assert_eq!(p.grown, 1.0, "a hidden cloud did not grow");
                behind += 1;
            } else {
                ahead += usize::from(p.grown == 0.0);
            }
        }
        assert!(behind > 20 && ahead > behind);
    }

    #[test]
    fn rain_waits_for_the_clouds() {
        let t = (0..10_000)
            .map(|i| DAY + f64::from(i) * 60.0)
            .find(|&t| run_at(t, false).is_some_and(|r| r.kind == Kind::Rain && t < r.start + 5.0))
            .expect("a rain run");
        let run = run_at(t, false).unwrap();
        let mut w = Weather::new(DVec2::ZERO, 1500.0, LOOK, 3, t, midnight(t), false, None);
        assert!(w.discs.is_empty());
        // Facing one way, only the clouds behind gather: never rain.
        let dt = 0.5;
        while w.time < run.fall_start + 60.0 {
            w.step(dt, DVec3::new(0.0, 0.0, 1.2), 0.0, DVec2::ZERO);
            assert_eq!(drops(&w), 0, "rain before the clouds");
        }
        assert!(!w.discs.is_empty() && w.overcast < 0.5);
        // Turning round and round, they cover the sky and the rain comes.
        let mut heading = 0.0;
        let mut rained = false;
        while w.time < run.fall_end - 30.0 {
            heading += 0.05;
            w.step(dt, DVec3::new(0.0, 0.0, 1.2), heading, DVec2::ZERO);
            rained |= drops(&w) > run.kind.drops() / 2;
        }
        assert!(rained && w.overcast > 0.6);
        // Every drop is in the box round the eye, none in the car.
        for s in &w.streaks {
            let a = DVec3::from(s.a.map(f64::from));
            assert!(a.distance(DVec3::new(0.0, 0.0, 1.2)) >= DRY);
            assert!(a.z > -BOX.z && a.z < BOX.z);
        }
    }

    #[test]
    fn cloud_shades_follow_the_sky() {
        let shade = |name: &str| {
            let level = crate::levels::builtin(name).unwrap().text;
            CloudLook::of(&crate::Level::parse(level).unwrap()).shade
        };
        assert!((shade("IndustrialZone") - 0.25).abs() < 0.01);
        assert_eq!(shade("City"), 0.2);
        assert_eq!(shade("CliffsideBeach"), 0.4);
        assert_eq!(shade("DeepDarkNight"), 0.0);
        let overpass = shade("Overpass");
        assert!(overpass > 0.25 && overpass < 0.4);
    }

    #[test]
    fn rain_and_snow_only_at_night_light_clouds_by_day() {
        let noon = |t: f64| (midnight(t).0, midnight(t).1 + 180.0);
        for kind in [Kind::Rain, Kind::Storm, Kind::Snow] {
            let forced = Some(Forced::Kind(kind));
            let mut w = Weather::new(DVec2::ZERO, 1500.0, LOOK, 3, DAY, noon(DAY), false, forced);
            w.step(0.1, DVec3::new(0.0, 0.0, 1.2), 0.0, DVec2::ZERO);
            assert!(w.night() < 0.01);
            assert!(!w.discs.is_empty() && w.discs.iter().all(|d| d.shade > 0.9));
            assert!(drops(&w) == 0 && w.overcast == 0.0 && w.flash == 0.0);
        }
        let mut w = Weather::new(
            DVec2::ZERO,
            1500.0,
            LOOK,
            3,
            DAY,
            midnight(DAY),
            false,
            Some(Forced::Kind(Kind::Rain)),
        );
        w.step(0.1, DVec3::new(0.0, 0.0, 1.2), 0.0, DVec2::ZERO);
        assert!(w.night() > 0.99 && w.discs.iter().all(|d| d.shade < 0.31));
    }

    #[test]
    fn day_cloud_shades() {
        let day = |name: &str| {
            let level = crate::levels::builtin(name).unwrap().text;
            CloudLook::of(&crate::Level::parse(level).unwrap()).day_shade
        };
        assert_eq!(day("IndustrialZone"), 0.95);
        assert_eq!(day("City"), 0.95);
        assert_eq!(day("CliffsideBeach"), 0.7);
        // The Cartoon look's sky is the Industrial Zone's on every level,
        // and so are its clouds.
        let level =
            |name: &str| crate::Level::parse(crate::levels::builtin(name).unwrap().text).unwrap();
        assert_eq!(
            CloudLook::in_cartoon(),
            CloudLook::of(&level("IndustrialZone"))
        );
        let industrial = level("IndustrialZone");
        assert_eq!(
            (industrial.sky_low, industrial.sky_high),
            crate::mesh::CARTOON_SKY
        );
    }

    #[test]
    fn forced_weather_is_there_at_once() {
        let mut w = Weather::new(
            DVec2::ZERO,
            1500.0,
            LOOK,
            3,
            DAY,
            midnight(DAY),
            false,
            Some(Forced::Kind(Kind::Snow)),
        );
        w.step(0.1, DVec3::new(0.0, 0.0, 1.2), 0.0, DVec2::new(30.0, 0.0));
        assert!(w.snowy && w.overcast > 0.8 && drops(&w) > Kind::Snow.drops() / 2);
        let mut w = Weather::new(
            DVec2::ZERO,
            1500.0,
            LOOK,
            3,
            DAY,
            midnight(DAY),
            false,
            Some(Forced::Lightning),
        );
        w.step(0.1, DVec3::new(0.0, 0.0, 1.2), 0.0, DVec2::ZERO);
        assert_eq!(w.flash, 1.0);
        let mut w = Weather::new(
            DVec2::ZERO,
            1500.0,
            LOOK,
            3,
            DAY,
            midnight(DAY),
            false,
            Some(Forced::Clear),
        );
        w.step(0.1, DVec3::new(0.0, 0.0, 1.2), 0.0, DVec2::ZERO);
        assert!(w.discs.is_empty() && drops(&w) == 0 && w.flash == 0.0);
    }
}
