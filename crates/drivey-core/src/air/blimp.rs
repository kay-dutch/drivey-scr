//! Overpass's advertising blimp: a modern white blimp cruising round
//! beside the road, high over the hot-air balloons, with a screen wrapped
//! round either side of its hull.  The screens show the City billboards'
//! pictures in turn, now and then the local time (see
//! [`crate::billboard`]): coloured in the Cartoon look and lit after
//! sunset, the hull's own white in the others.

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use super::Way;
use crate::billboard::{self, BOARD, MADE_UP, Show, Tri};
use crate::mesh::MeshData;
use crate::road::Road;
use crate::shapes::{Mesh, range};
use crate::train::WINDOW_BLINK;

/// Shades of the blimp: a white hull and screens, off-white fins, gondola
/// and engines.
const HULL_SHADE: f64 = 0.9;
const GONDOLA_SHADE: f64 = 0.75;

/// The blimp's length, metres; how far beyond the road it cruises round,
/// how high, how fast.
const LENGTH: (f64, f64) = (60.0, 70.0);
const OFF: (f64, f64) = (110.0, 170.0);
const HEIGHT: (f64, f64) = (138.0, 143.0);
const SPEED: (f64, f64) = (6.0, 8.0);
/// So that no two passes look alike, it rises and sinks this many metres
/// and swings this many metres nearer and farther, each over its own
/// stretch of flight (metres, not a lap's length).
const DRIFT_HEIGHT: (f64, f64) = (10.0, 2900.0);
const DRIFT_ASIDE: (f64, f64) = (35.0, 3700.0);
/// It heads, and drifts aside, along its way this many metres ahead and
/// behind, so that it turns smoothly between the way's points.
const LOOK: f64 = 30.0;
/// Once a lap it crosses over the road to the loop's inside and back
/// again, each in an S over this many metres of its way: the first
/// crossing somewhere in the first `FIRST_CROSS` of the loop, the second
/// `INSIDE` of the loop after it.
const CROSS_SPAN: f64 = 200.0;
const FIRST_CROSS: (f64, f64) = (0.1, 0.6);
const INSIDE: (f64, f64) = (0.2, 0.3);
/// Over how long a stretch of road it swings out and in, and how much its
/// way's bends are smoothed, metres; the spacing of its way's points.
const SWAY: f64 = 1500.0;
const SMOOTH: f64 = 120.0;
const STEP: f64 = 5.0;

/// The screens: from where to where along the hull (0 tail, 1 nose), and
/// how far round it (radians, centred on the hull's side).
const SCREEN: (f64, f64) = (0.27, 0.79);
const SCREEN_ARC: f64 = 1.95;
/// How far a picture's layers stand off the hull, metres: the first, and
/// each one more.
const STAND_OFF: (f64, f64) = (0.06, 0.05);
/// The longest edge of a picture's triangles before they are bent round
/// the hull, in board units (a board is [`BOARD`]).
const TESSELLATE: f64 = 0.35;

/// How long each picture shows, seconds; the order they show in: an ad
/// for one of the author's screen savers, then a seasonal one, then the
/// time.
pub(super) const SLOT: f64 = 20.0;
const OWN: [Show; 4] = [
    Show::AlienAquarium,
    Show::MatrixDreams,
    Show::Space27,
    Show::NoSignal,
];
const FESTIVE: [Show; 3] = [Show::Tree, Show::Snowman, Show::Greeting];

/// Every picture a screen can carry, in model order.
pub(super) const PICTURES: [Show; 12] = [
    OWN[0],
    OWN[1],
    OWN[2],
    OWN[3],
    MADE_UP[0],
    MADE_UP[1],
    MADE_UP[2],
    MADE_UP[3],
    FESTIVE[0],
    FESTIVE[1],
    FESTIVE[2],
    Show::Clock,
];

/// What the screens show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    /// One of [`PICTURES`] (by index).
    Picture(usize),
    /// The clock: its index in [`PICTURES`], with the lit digits over it.
    Clock(usize),
}

/// What the screens show `time` seconds in, festive or not, shuffled by
/// `deck`: in turn an own ad, a seasonal picture and the time, each for
/// [`SLOT`] seconds.  The ads come in a shuffled order, each once before
/// any comes again, and never the same twice running.
pub(super) fn screen(time: f64, festive: bool, deck: u64) -> Screen {
    let slot = (time / SLOT).floor().max(0.0) as usize;
    let round = slot / 3;
    let index = |show: Show| PICTURES.iter().position(|&p| p == show).unwrap_or(0);
    match slot % 3 {
        0 => Screen::Picture(index(OWN[shuffled(OWN.len(), round, deck)])),
        1 if festive => Screen::Picture(index(FESTIVE[shuffled(FESTIVE.len(), round, deck ^ 0xF)])),
        1 => Screen::Picture(index(MADE_UP[shuffled(MADE_UP.len(), round, deck ^ 0xA)])),
        _ => Screen::Clock(index(Show::Clock)),
    }
}

/// The `k`th of an endless run of shuffles of `n` things (by `deck`):
/// each shuffle holds every one once, and one never follows itself where
/// two shuffles meet.
fn shuffled(n: usize, k: usize, deck: u64) -> usize {
    let order = |round: usize| {
        let mut order: Vec<usize> = (0..n).collect();
        fastrand::Rng::with_seed(deck ^ (round as u64).wrapping_mul(0x9E37_79B9))
            .shuffle(&mut order);
        order
    };
    let (round, at) = (k / n, k % n);
    let mut this = order(round);
    if round > 0 && n > 1 && order(round - 1).last() == this.first() {
        this.swap(0, 1);
    }
    this[at]
}

/// The blimp's proportions.
#[derive(Debug, Clone, Copy)]
pub(super) struct Hull {
    length: f64,
    /// The hull's greatest radius.
    radius: f64,
}

impl Hull {
    pub(super) fn random(rng: &mut fastrand::Rng) -> Hull {
        let length = range(rng, LENGTH);
        Hull {
            length,
            radius: length * range(rng, (0.14, 0.155)),
        }
    }

    /// The hull's radius `s` of the way from tail (0) to nose (1): a
    /// modern blimp's, widest a little ahead of the middle, a round nose,
    /// a longer taper to a pointed tail.
    fn r(&self, s: f64) -> f64 {
        const MID: f64 = 0.55;
        let k = if s < MID {
            (MID - s) / MID
        } else {
            (s - MID) / (1.0 - MID)
        };
        let round = (1.0 - k.min(1.0).powi(2)).max(0.0).sqrt();
        // The tail tapers almost straight in its last part.
        let taper = if s < MID { round.powf(1.3) } else { round };
        self.radius * taper
    }

    /// The point on the hull's axis `s` of the way from tail to nose.
    fn y(&self, s: f64) -> f64 {
        (s - 0.5) * self.length
    }

    /// Where the point (u, v) of a picture on the starboard (`side` 1) or
    /// port (-1) screen lands, on layer `layer`: the picture reads from
    /// left to right for someone looking at that side.
    fn on_screen(&self, p: DVec2, layer: u8, side: f64) -> DVec3 {
        let k = p.x / BOARD.0;
        let s = if side > 0.0 {
            SCREEN.0 + (SCREEN.1 - SCREEN.0) * k
        } else {
            SCREEN.1 - (SCREEN.1 - SCREEN.0) * k
        };
        let a = (p.y / BOARD.1 - 0.5) * SCREEN_ARC;
        let r = self.r(s) + STAND_OFF.0 + STAND_OFF.1 * f64::from(layer);
        DVec3::new(side * r * a.cos(), self.y(s), r * a.sin())
    }
}

/// The blimp and its navigation lamps (point, colour: 0 white, 1 red, 2
/// green): a short, fat white hull, four big tail fins in a cross, a small
/// gondola close under the hull with windows lit after sunset and an
/// engine on either side.  The hull's axis is at z = 0.
pub(super) fn hull(d: &Hull) -> (MeshData, Vec<(DVec3, u32)>) {
    let mut hull = Mesh::new(HULL_SHADE);
    const SIDES: usize = 24;
    let section = |s: f64| -> Vec<DVec3> {
        let r = d.r(s).max(0.02);
        (0..SIDES)
            .map(|i| {
                let a = i as f64 / SIDES as f64 * TAU;
                DVec3::new(r * a.cos(), d.y(s), r * a.sin())
            })
            .collect()
    };
    let rings: Vec<Vec<DVec3>> = (0..=48)
        .map(|i| section(0.005 + 0.99 * f64::from(i) / 48.0))
        .collect();
    hull.cap(&rings[0]);
    hull.rings(&rings);
    let mut out = hull.finish();
    // Four square-cut fins at the tail, top, bottom, port and starboard,
    // off-white like the gondola.
    let mut fins = Mesh::new(GONDOLA_SHADE);
    let (root0, root1, tip0, tip1) = (0.06, 0.24, 0.06, 0.2);
    let span = d.radius * 0.75;
    for dir in [DVec3::Z, -DVec3::Z, DVec3::X, -DVec3::X] {
        let root = |s: f64| DVec3::new(0.0, d.y(s), 0.0) + dir * d.r(s) * 0.95;
        let tip = |s: f64| DVec3::new(0.0, d.y(s), 0.0) + dir * (d.r(root0 + 0.05) + span);
        fins.quad([root(root0), root(root1), tip(tip1), tip(tip0)]);
    }
    out.append(fins.finish());
    // The gondola, close under the hull ahead of the middle.
    let mut gondola = Mesh::new(GONDOLA_SHADE);
    let (g0, g1) = (d.y(0.5), d.y(0.68));
    let top = -d.r(0.6) * 0.9;
    let bottom = -d.radius * 1.22;
    let w = d.radius * 0.22;
    let at = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let corners = |z: f64, k: f64| {
        vec![
            at(-w * k, g0, z),
            at(w * k, g0, z),
            at(w * k * 0.85, g1, z),
            at(-w * k * 0.85, g1, z),
        ]
    };
    gondola.cap(&corners(bottom, 0.9));
    gondola.rings(&[corners(bottom, 0.9), corners(top, 1.0)]);
    let windows = 6;
    for side in [-1.0, 1.0] {
        for k in 0..windows {
            let y0 = g0 + (g1 - g0) * (0.3 + f64::from(k)) / f64::from(windows);
            let y1 = g0 + (g1 - g0) * (0.8 + f64::from(k)) / f64::from(windows);
            let (z0, z1) = (
                bottom + (top - bottom) * 0.3,
                bottom + (top - bottom) * 0.75,
            );
            let x = side * w * 0.97;
            gondola.quad_blink(
                [at(x, y0, z0), at(x, y1, z0), at(x, y1, z1), at(x, y0, z1)],
                WINDOW_BLINK,
            );
        }
    }
    // An engine on either side at the gondola's back.
    for side in [-1.0, 1.0] {
        let pod = at(side * w * 1.9, g0 + (g1 - g0) * 0.1, (top + bottom) / 2.0);
        gondola.wire(at(side * w * 0.9, pod.y, pod.z), pod, d.radius * 0.05, 0.0);
        gondola.tube(
            pod + DVec3::Y * d.length * 0.025,
            pod - DVec3::Y * d.length * 0.025,
            d.radius * 0.1,
            8,
            true,
        );
    }
    out.append(gondola.finish());
    let lamps = vec![
        (at(-w * 2.0, g0, (top + bottom) / 2.0), 1),
        (at(w * 2.0, g0, (top + bottom) / 2.0), 2),
        (at(0.0, d.y(0.0), 0.0), 0),
        (at(0.0, d.y(0.55), d.radius), 0),
    ];
    (out, lamps)
}

/// `tris` (a picture, in board units) bent round both of the hull's
/// screens.  The screens' own white is the hull's, so in the looks that
/// leave the pictures out they vanish into it.
fn bend(d: &Hull, tris: &[Tri]) -> MeshData {
    let mut fine = Vec::new();
    for t in tris {
        split(*t, &mut fine);
    }
    let mut m = Mesh::new(HULL_SHADE);
    for side in [1.0, -1.0] {
        for t in &fine {
            let [a, b, c] = t.corners.map(|p| d.on_screen(p, t.layer, side));
            // Facing out on both sides.
            if side > 0.0 {
                m.tri_blink(a, b, c, billboard::screen_blink(t.colour));
            } else {
                m.tri_blink(a, c, b, billboard::screen_blink(t.colour));
            }
        }
    }
    m.finish()
}

/// `t` cut at the middle of its longest edge until no edge is longer than
/// [`TESSELLATE`], into `out`.
fn split(t: Tri, out: &mut Vec<Tri>) {
    let [a, b, c] = t.corners;
    let edges = [(a, b, c), (b, c, a), (c, a, b)];
    let (p, q, r) = edges
        .into_iter()
        .max_by(|x, y| x.0.distance(x.1).total_cmp(&y.0.distance(y.1)))
        .unwrap_or((a, b, c));
    if p.distance(q) <= TESSELLATE {
        out.push(t);
        return;
    }
    let mid = (p + q) / 2.0;
    split(
        Tri {
            corners: [p, mid, r],
            ..t
        },
        out,
    );
    split(
        Tri {
            corners: [mid, q, r],
            ..t
        },
        out,
    );
}

/// The screens showing each of [`PICTURES`], in order.
pub(super) fn screens(d: &Hull, seed: u64) -> Vec<MeshData> {
    PICTURES
        .iter()
        .enumerate()
        .map(|(k, &show)| {
            let mut rng = fastrand::Rng::with_seed(seed ^ 0xB11F ^ k as u64);
            bend(d, &billboard::picture(show, &mut rng))
        })
        .collect()
}

/// The clock's lit digits: for each of its four places, the ten digits,
/// on both screens (model `place * 10 + digit`).
pub(super) fn digits(d: &Hull) -> Vec<MeshData> {
    (0..4)
        .flat_map(|place| (0..10).map(move |digit| (place, digit)))
        .map(|(place, digit)| bend(d, &billboard::lit_digit(place, digit)))
        .collect()
}

/// The models to show for `minutes` past local midnight: offsets into
/// [`digits`]'s models, one a place.
pub(super) fn time(minutes: u32) -> [usize; 4] {
    let (h, m) = ((minutes / 60) % 24, minutes % 60);
    [h / 10, h % 10, m / 10, m % 10]
        .into_iter()
        .enumerate()
        .map(|(place, digit)| place * 10 + digit as usize)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap_or([0, 10, 20, 30])
}

/// The blimp's flight: backwards round its way beside the road, rising and
/// sinking a little.
#[derive(Debug, Clone)]
pub(super) struct Flight {
    way: Way,
    start: f64,
    speed: f64,
    height: f64,
    /// Rising and sinking: (amplitude in metres, period in seconds, phase).
    bob: (f64, f64, f64),
    /// Where in their stretches its drifts in height and aside start,
    /// radians.
    drift: (f64, f64),
    /// What shuffles its screens' pictures.
    pub(super) deck: u64,
}

impl Flight {
    /// Its flight round the loop `road`.
    pub(super) fn new(road: &Road, rng: &mut fastrand::Rng) -> Flight {
        let way = beside(road, rng);
        Flight {
            start: rng.f64() * way.length(),
            way,
            speed: range(rng, SPEED),
            height: range(rng, HEIGHT),
            bob: (
                range(rng, (2.0, 4.0)),
                range(rng, (40.0, 80.0)),
                rng.f64() * TAU,
            ),
            drift: (rng.f64() * TAU, rng.f64() * TAU),
            deck: rng.u64(..),
        }
    }

    /// Where it is `time` seconds in, which way it heads, how high, and
    /// how its nose dips.
    pub(super) fn at(&self, time: f64) -> (DVec2, f64, f64, f64) {
        let flown = self.speed * time;
        let wander = |(size, stretch): (f64, f64), phase: f64, flown: f64| {
            size * (TAU * flown / stretch + phase).sin()
        };
        // On its way `f` metres flown; the way it goes there; where it is
        // then, drifted aside square to that.
        let on_way = |f: f64| self.way.place(self.start - f).0;
        let going = |f: f64| (on_way(f + LOOK) - on_way(f - LOOK)).normalize_or_zero();
        let place = |f: f64| on_way(f) + going(f).perp() * wander(DRIFT_ASIDE, self.drift.1, f);
        let heading = (place(flown + LOOK) - place(flown - LOOK)).to_angle();
        let (amp, period, phase) = self.bob;
        let wave = TAU * time / period + phase;
        (
            place(flown),
            heading,
            self.height + wander(DRIFT_HEIGHT, self.drift.0, flown) + amp * wave.sin(),
            0.02 * wave.cos(),
        )
    }
}

/// The blimp's way round the loop `road`: out beside it on the loop's
/// outside, swinging nearer and farther, but for a stretch on its inside.
fn beside(road: &Road, rng: &mut fastrand::Rng) -> Way {
    let length = road.length().max(1.0);
    let n = ((length / STEP) as usize).max(16);
    let points: Vec<DVec2> = (0..n).map(|i| road.point(i as f64 / n as f64)).collect();
    // Twice the loop's signed area: negative when it runs clockwise, its
    // outside then on its left (the normal's side).
    let area: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.perp_dot(*b))
        .sum();
    let out = if area < 0.0 { 1.0 } else { -1.0 };
    let sway = rng.f64() * TAU;
    let first = range(rng, FIRST_CROSS);
    let second = first + range(rng, INSIDE);
    let span = CROSS_SPAN / length;
    let over = |t: f64, at: f64| {
        let x = ((t - at) / span + 0.5).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let raw: Vec<DVec2> = (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let k = 0.5 + 0.5 * (t * length / SWAY * TAU + sway).sin();
            let off = OFF.0 + (OFF.1 - OFF.0) * k;
            let keep = out * (1.0 - 2.0 * (over(t, first) - over(t, second)));
            points[i] + road.normal(t) * keep * off
        })
        .collect();
    Way::new(&raw, ((SMOOTH / STEP) as usize).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_screens_take_turns_and_show_the_time_every_third_slot() {
        let shows = |festive| -> Vec<Screen> {
            (0..12)
                .map(|k| screen(f64::from(k) * SLOT + 1.0, festive, 5))
                .collect()
        };
        let plain = shows(false);
        let clocks = plain
            .iter()
            .filter(|s| matches!(s, Screen::Clock(_)))
            .count();
        assert_eq!(clocks, 4);
        for (shows, festive) in [(plain, false), (shows(true), true)] {
            for s in shows {
                if let Screen::Picture(i) = s {
                    let show = PICTURES[i];
                    assert_ne!(show, Show::Clock);
                    assert!(!festive || !MADE_UP.contains(&show));
                    assert!(festive || !FESTIVE.contains(&show));
                }
            }
        }
        // Each own ad comes round once in four rounds, in an order of its
        // own for each deck; never twice running.
        let own = |deck: u64| -> Vec<Screen> {
            (0..40)
                .map(|k| screen(f64::from(k * 3) * SLOT, false, deck))
                .collect()
        };
        for ad in OWN {
            let i = PICTURES.iter().position(|&p| p == ad).unwrap();
            assert_eq!(
                own(5)[..4]
                    .iter()
                    .filter(|&&s| s == Screen::Picture(i))
                    .count(),
                1
            );
        }
        assert!(own(5).windows(2).all(|w| w[0] != w[1]));
        assert_ne!(own(5), own(6));
    }

    #[test]
    fn the_screens_wrap_round_the_hull_on_both_sides() {
        let mut rng = fastrand::Rng::with_seed(3);
        let d = Hull::random(&mut rng);
        let screens = screens(&d, 3);
        assert_eq!(screens.len(), PICTURES.len());
        for m in &screens {
            assert!(m.vertices.iter().any(|v| v.pos[0] > 0.0));
            assert!(m.vertices.iter().any(|v| v.pos[0] < 0.0));
            for v in &m.vertices {
                let p = DVec3::new(
                    f64::from(v.pos[0]),
                    f64::from(v.pos[1]),
                    f64::from(v.pos[2]),
                );
                let s = p.y / d.length + 0.5;
                let off = p.x.hypot(p.z) - d.r(s);
                // Just off the hull, never inside it.
                assert!((0.0..0.5).contains(&off), "{off} m off the hull");
            }
        }
        assert_eq!(digits(&d).len(), 40);
        assert_eq!(time(21 * 60 + 47), [2, 11, 24, 37]);
    }

    #[test]
    fn it_turns_smoothly() {
        let level = crate::Level::builtin("Overpass").unwrap().unwrap();
        let models = level.model(3).unwrap();
        let mut rng = fastrand::Rng::with_seed(3);
        let f = Flight::new(models.main_road(), &mut rng);
        // Its heading at 30 frames a second, over two laps.
        let lap = f.way.length() / f.speed;
        let headings: Vec<f64> = (0..(2.0 * lap * 30.0) as usize)
            .map(|k| f.at(k as f64 / 30.0).1)
            .collect();
        let turns: Vec<f64> = headings
            .windows(2)
            .map(|w| (w[1] - w[0] + std::f64::consts::PI).rem_euclid(TAU) - std::f64::consts::PI)
            .collect();
        // Never a jump in heading (stepping from one of its way's points
        // to the next turned it up to 0.04 rad at once), and its rate of
        // turn changes gently.
        let most = turns.iter().fold(0.0f64, |m, t| m.max(t.abs()));
        let kink = turns
            .windows(2)
            .fold(0.0f64, |m, w| m.max((w[1] - w[0]).abs()));
        assert!(most < 0.004, "a turn of {most} rad in a frame");
        assert!(kink < 4e-4, "a kink of {kink} rad in its turning");
    }

    #[test]
    fn it_keeps_outside_but_for_a_stretch_inside() {
        let level = crate::Level::builtin("Overpass").unwrap().unwrap();
        let models = level.model(3).unwrap();
        let road = models.main_road();
        let way = beside(road, &mut fastrand::Rng::with_seed(3));
        let samples: Vec<(DVec2, DVec2)> = (0..800)
            .map(|i| {
                let t = f64::from(i) / 800.0;
                (road.point(t), road.normal(t))
            })
            .collect();
        // Which side of the nearest bit of road each point of its way is.
        let sides: Vec<bool> = way
            .points
            .iter()
            .map(|&p| {
                let (at, normal) = samples
                    .iter()
                    .min_by(|a, b| a.0.distance(p).total_cmp(&b.0.distance(p)))
                    .unwrap();
                (p - *at).dot(*normal) > 0.0
            })
            .collect();
        let one = sides.iter().filter(|&&s| s).count() as f64 / sides.len() as f64;
        let outside = one.max(1.0 - one);
        assert!(
            (0.6..0.92).contains(&outside),
            "{outside} of the way outside"
        );
    }

    #[test]
    fn no_two_laps_fly_alike() {
        let level = crate::Level::builtin("Overpass").unwrap().unwrap();
        let models = level.model(3).unwrap();
        let mut rng = fastrand::Rng::with_seed(3);
        let f = Flight::new(models.main_road(), &mut rng);
        let lap = f.way.length() / f.speed;
        for k in 0..20 {
            let t = f64::from(k) * 37.0;
            let (a, _, ha, _) = f.at(t);
            let (b, _, hb, _) = f.at(t + lap);
            // Round the same way, but higher or lower, nearer or farther.
            assert!(
                a.distance(b) > 3.0 || (ha - hb).abs() > 3.0,
                "lap {k} repeats"
            );
            assert!(a.distance(b) < 2.0 * DRIFT_ASIDE.0 + 1.0);
            assert!(ha > 110.0 && hb > 110.0);
        }
    }

    #[test]
    fn the_blimp_carries_lit_windows_and_its_lamps() {
        let mut rng = fastrand::Rng::with_seed(3);
        let d = Hull::random(&mut rng);
        let (mesh, lamps) = hull(&d);
        assert!(mesh.vertices.iter().any(|v| v.blink == WINDOW_BLINK));
        // Red to port (-x), green to starboard.
        for &(p, c) in &lamps {
            match c {
                1 => assert!(p.x < 0.0),
                2 => assert!(p.x > 0.0),
                _ => {}
            }
        }
    }
}
