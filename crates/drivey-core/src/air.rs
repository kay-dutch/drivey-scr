//! Aircraft over the open levels: 19th-century balloons in their gores'
//! colours drifting with the wind over the railway, with Robur's
//! Albatross; modern hot-air balloons in bright colours drifting over the
//! coast road and Overpass, with a blimp cruising round above them; a
//! helicopter and airliners over the City.  Posed like cars (see [`crate::camera::car_model`]):
//! model +y forward, +x starboard, +z up, at the pose's height.

mod albatross;
mod hot_air;
mod skyline;

use std::f64::consts::TAU;

use glam::{DVec2, DVec3};

use crate::cargen::CarModel;
use crate::mesh::{MeshData, Star, Vertex};
use crate::road::Road;
use crate::shapes::{Mesh, range};
use crate::train::WINDOW_BLINK;
use crate::{Level, camera::Pose};

/// What flies over a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Craft {
    /// 19th-century balloons drifting with the wind: the railway.
    Balloon,
    /// Modern hot-air balloons drifting with the wind and a blimp
    /// cruising round above them: the coast road and Overpass.
    HotAir,
    /// A helicopter circling the towers and now and then an airliner high
    /// over them: the City.
    City,
}

/// What flies over `level`, if anything.
pub fn craft(level: &Level) -> Option<Craft> {
    if crate::train::runs_on(level) {
        Some(Craft::Balloon)
    } else if crate::coast::runs_on(level) || level.name == "Overpass" {
        Some(Craft::HotAir)
    } else if crate::city::runs_on(level) {
        Some(Craft::City)
    } else {
        None
    }
}

/// Shade of a balloon's basket and cables, and the darkest of its
/// envelope's tones (its stripes take their own colours in the Cartoon
/// look).
const BALLOON_SHADE: f64 = 0.07;
/// Size of the lantern hanging at a balloon's basket, metres.
const LANTERN: f32 = 0.9;
/// Shades of a dirigible: a white hull and fins, an off-white gondola
/// and engines.
const HULL_SHADE: f64 = 0.9;
const GONDOLA_SHADE: f64 = 0.75;

/// How many balloons drift over the railway, their envelopes' radius,
/// metres, how high (under the level's own clouds), how fast, and how far
/// beyond the railway they go
/// before coming round again (so small that nobody sees them go).
const BALLOONS: usize = 5;
const ENVELOPE: (f64, f64) = (9.0, 12.0);
const BALLOON_HEIGHT: (f64, f64) = (60.0, 150.0);
const BALLOON_SPEED: (f64, f64) = (3.0, 5.0);
const BALLOON_BEYOND: f64 = 2000.0;
/// How far to the side of the railway's centre the balloons' lines pass.
const BALLOON_ASIDE: f64 = 400.0;

/// A dirigible's length, metres; how far beyond the road it cruises round,
/// how high, how fast.
const DIRIGIBLE_LENGTH: (f64, f64) = (55.0, 80.0);
const DIRIGIBLE_OFF: (f64, f64) = (60.0, 110.0);
const DIRIGIBLE_HEIGHT: (f64, f64) = (150.0, 165.0);
const DIRIGIBLE_SPEED: (f64, f64) = (9.0, 14.0);
/// Over how long a stretch of road the dirigible swings out and in, and
/// how much its way's bends are smoothed, metres; the spacing of its
/// way's points.
const DIRIGIBLE_SWAY: f64 = 1500.0;
const DIRIGIBLE_SMOOTH: f64 = 60.0;
const DIRIGIBLE_STEP: f64 = 5.0;
/// Modern hot-air balloons: how high their baskets float, metres (below
/// the dirigible, above the coast's cliff), and how far they rise and sink.
const HOT_AIR_HEIGHT: (f64, f64) = (45.0, 95.0);
const HOT_AIR_BOB: (f64, f64) = (3.0, 6.0);
/// How far past the level's edge their lines run, and how far either side
/// of its centre they spread, metres: close over the road, so that one or
/// two are always in sight.
const HOT_AIR_SPREAD: (f64, f64) = (500.0, 250.0);
/// The size of a burner's flame, metres.
const FLAME: f32 = 1.4;
/// How far off a balloon is out of sight even in front, metres.
const OUT_OF_SIGHT: f64 = 2500.0;
/// Size of its navigation lamps, metres.
const NAV_LAMP: f32 = 2.5;

/// The models [`Air`] poses for `craft`, picked by `seed`: one for each
/// balloon and the Albatross's drawings; each hot-air balloon and the
/// dirigible; or the City's aircraft.
pub fn build_models(craft: Craft, seed: u64) -> Vec<CarModel> {
    let mut rng = fastrand::Rng::with_seed(seed ^ 0xA1F7);
    let solid = |opaque| CarModel {
        opaque,
        windows: MeshData::default(),
    };
    match craft {
        Craft::Balloon => (0..BALLOONS)
            .map(|_| {
                let r = range(&mut rng, ENVELOPE);
                solid(balloon(r, &mut rng).0)
            })
            .chain((0..albatross::FRAMES).map(|f| CarModel {
                opaque: albatross::model(f).0,
                windows: albatross::searchlight(),
            }))
            .collect(),
        Craft::HotAir => {
            // The balloons, the dirigible, then the balloons lit by their
            // burners.
            let (plain, lit): (Vec<CarModel>, Vec<CarModel>) = (0..BALLOONS)
                .map(|_| {
                    let r = hot_air::radius(&mut rng);
                    let (plain, lit, _) = hot_air::balloon(r, &mut rng);
                    (solid(plain), solid(lit))
                })
                .unzip();
            let mut models = plain;
            models.push(solid(dirigible(&Dirigible::random(&mut rng)).0));
            models.extend(lit);
            models
        }
        Craft::City => skyline::models()
            .into_iter()
            .map(|(opaque, windows)| CarModel { opaque, windows })
            .collect(),
    }
}

/// A closed way round a loop, its bends smoothed, with the distance along
/// it to each point (the last the whole way round), for craft that fly
/// round beside the road.
#[derive(Debug, Clone)]
struct Way {
    points: Vec<DVec2>,
    lengths: Vec<f64>,
}

impl Way {
    /// Through `raw` (a closed loop, evenly spaced), smoothed by a moving
    /// average `window` points each way, twice.
    fn new(raw: &[DVec2], window: usize) -> Way {
        let n = raw.len();
        let smooth = |pts: &[DVec2]| -> Vec<DVec2> {
            (0..n)
                .map(|i| {
                    let sum: DVec2 = (0..=2 * window)
                        .map(|k| pts[(i + n * (window / n + 1) + k - window) % n])
                        .sum();
                    sum / (2 * window + 1) as f64
                })
                .collect()
        };
        let points = smooth(&smooth(raw));
        let mut lengths = Vec::with_capacity(n + 1);
        lengths.push(0.0);
        for i in 0..n {
            let last = lengths[i];
            lengths.push(last + points[i].distance(points[(i + 1) % n]));
        }
        Way { points, lengths }
    }

    /// The whole way round, metres.
    fn length(&self) -> f64 {
        self.lengths[self.points.len()]
    }

    /// Where `s` metres round it is (any real; wraps), and the heading
    /// going backwards round it.
    fn place(&self, s: f64) -> (DVec2, f64) {
        let n = self.points.len();
        let s = s.rem_euclid(self.length());
        let i = self.lengths.partition_point(|&l| l <= s).clamp(1, n) - 1;
        let (a, b) = (self.points[i], self.points[(i + 1) % n]);
        let k = ((s - self.lengths[i]) / (self.lengths[i + 1] - self.lengths[i]).max(1e-9))
            .clamp(0.0, 1.0);
        (a.lerp(b, k), (a - b).to_angle())
    }
}

/// A searchlight's beam, in its craft's own frame (+y forward, +x to
/// starboard): a square shaft from `lamp`, dipping `dip` radians below
/// straight ahead, `length` metres long, its half-width growing from
/// `width.0` to `width.1`; see-through, `alpha.0` at the lamp, `alpha.1`
/// `knee` of the way along, and none at its end, so that it fades out in
/// the air.  Shown after sunset in the Cartoon look only (blink 250).
struct Beam {
    lamp: DVec3,
    dip: f64,
    length: f64,
    width: (f64, f64),
    alpha: (f32, f32),
    knee: f64,
}

/// The triangles of `b`, for a model's see-through part.
fn beam(b: &Beam) -> MeshData {
    let mut data = MeshData::default();
    let dir = DVec3::new(0.0, b.dip.cos(), -b.dip.sin());
    let up = DVec3::X.cross(dir).normalize();
    let vertex = |p: DVec3, alpha: f32| Vertex {
        pos: [p.x as f32, p.y as f32, p.z as f32],
        shade: 1.0,
        alpha,
        fade: 0.0,
        bulge: 0.0,
        blink: crate::coast::BEAM_BLINK,
        id: 0,
    };
    let corner = |r: f64, k: usize| {
        let w = b.width.0 + (b.width.1 - b.width.0) * r / b.length;
        let (x, z) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][k];
        b.lamp + dir * r + (DVec3::X * x + up * z) * w
    };
    let stops = [
        (0.0, b.alpha.0),
        (b.knee * b.length, b.alpha.1),
        (b.length, 0.0),
    ];
    for pair in stops.windows(2) {
        let ((r0, a0), (r1, a1)) = (pair[0], pair[1]);
        for k in 0..4 {
            let j = (k + 1) % 4;
            let (p, q) = (vertex(corner(r0, k), a0), vertex(corner(r0, j), a0));
            let (c, d) = (vertex(corner(r1, j), a1), vertex(corner(r1, k), a1));
            data.vertices.extend([p, q, c, p, c, d]);
        }
    }
    data
}

/// The colours a balloon's gores may carry, in the Cartoon look (the
/// shader's `stripe_colour`), the muted ones of 19th-century balloons:
/// cream, crimson, ochre, navy, forest green, soft blue, brick, plum.
pub const STRIPES: usize = 8;
/// Cream, the commonest of them.
const CREAM: usize = 0;
/// Ochre gold, also the Albatross's brass and its flag's sun and stars.
const OCHRE: usize = 2;

/// Two more painted colours past the balloons' (the shader's
/// `stripe_colour` 8 and 9): the Albatross's deep blue hull, and the red
/// of the band along its top and of its pennant.
const AZURE: usize = STRIPES;
const RED: usize = STRIPES + 1;

/// The [`Vertex::blink`](crate::mesh::Vertex::blink) value that marks
/// painted colour `k` (a balloon stripe below `STRIPES`, then [`AZURE`]
/// and [`RED`]).
fn stripe_blink(k: usize) -> f32 {
    (240 + k.min(RED)) as f32 / 255.0
}

/// The blink values of a modern hot-air balloon's colour `k` (of
/// [`hot_air::COLOURS`]): as it is (190 up), and glowing, lit from inside
/// by its burner after sunset (204 up).
fn bright_blink(k: usize) -> f32 {
    (190 + k.min(hot_air::COLOURS - 1)) as f32 / 255.0
}
fn glow_blink(k: usize) -> f32 {
    (204 + k.min(hot_air::COLOURS - 1)) as f32 / 255.0
}

/// A 19th-century balloon with an envelope of radius `r`, coloured by
/// `rng`: a round envelope narrowing to a short pointed neck, its gores
/// in two colours by turns (now and then with a band round the middle),
/// a load ring under it and long ropes down to a small basket.  The
/// basket's floor is at z = 0.  Returns it and where its lantern hangs.
fn balloon(r: f64, rng: &mut fastrand::Rng) -> (MeshData, DVec3) {
    const GORES: usize = 16;
    const ROWS: usize = 16;
    // Cream and another colour, or two others.
    let pair = |rng: &mut fastrand::Rng| -> [usize; 2] {
        let a = if rng.f64() < 0.6 {
            CREAM
        } else {
            1 + rng.usize(..STRIPES - 1)
        };
        let mut b = 1 + rng.usize(..STRIPES - 1);
        while b == a {
            b = 1 + rng.usize(..STRIPES - 1);
        }
        [a, b]
    };
    let gores = pair(rng);
    let band = (rng.f64() < 0.35).then(|| 1 + rng.usize(..STRIPES - 1));
    let basket = (r * 0.12).max(1.0);
    let hang = r * 1.0;
    let neck_z = basket + hang;
    // The profile from the neck's point (t 0) up to the crown (t 1): a
    // short cone into a sphere.
    const NECK: f64 = 0.18;
    let profile = |t: f64| -> (f64, f64) {
        if t < NECK {
            let k = t / NECK;
            // The cone meets the sphere 40 degrees below its equator.
            let a = -40.0_f64.to_radians();
            let (zj, xj) = (r * (1.0 + a.sin()), r * a.cos());
            (zj * k, (0.06 * r) + (xj - 0.06 * r) * k.powf(1.4))
        } else {
            let a =
                -40.0_f64.to_radians() + (t - NECK) / (1.0 - NECK) * (90.0_f64 + 40.0).to_radians();
            (r * (1.0 + a.sin()), r * a.cos())
        }
    };
    let point = |row: usize, gore: usize| {
        let (z, x) = profile(row as f64 / ROWS as f64);
        let a = gore as f64 / GORES as f64 * TAU;
        DVec3::new(x * a.cos(), x * a.sin(), neck_z + z)
    };
    let equator = (NECK + (1.0 - NECK) * 40.0 / 130.0) * ROWS as f64;
    let colour = |row: usize, gore: usize| -> usize {
        match band {
            Some(k) if (row as f64 - equator).abs() < 1.0 => k,
            _ => gores[gore % 2],
        }
    };
    // One mesh per colour, its shade a little different from the next so
    // the gores show as tones in the looks without colour.
    let mut panels: Vec<Mesh> = (0..STRIPES)
        .map(|k| Mesh::new(BALLOON_SHADE + 0.06 * (k % 2) as f64))
        .collect();
    for row in 0..ROWS {
        for gore in 0..GORES {
            let next = (gore + 1) % GORES;
            let k = colour(row, gore);
            panels[k].quad_blink(
                [
                    point(row, gore),
                    point(row, next),
                    point(row + 1, next),
                    point(row + 1, gore),
                ],
                stripe_blink(k),
            );
        }
    }
    let mut out = MeshData::default();
    for m in panels {
        out.append(m.finish());
    }
    // The load ring, the ropes and the basket, dark.
    let mut m = Mesh::new(BALLOON_SHADE);
    let load = neck_z - hang * 0.2;
    let lr = r * 0.22;
    let ring: Vec<DVec3> = (0..10)
        .map(|i| {
            let a = f64::from(i) / 10.0 * TAU;
            DVec3::new(lr * a.cos(), lr * a.sin(), load)
        })
        .collect();
    for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        m.wire(*a, *b, 0.1, 0.0);
    }
    // Ropes from the envelope's widest part down to the ring, and from the
    // ring to the basket.
    for i in 0..8 {
        let a = f64::from(i) / 8.0 * TAU;
        let side = DVec3::new(a.cos(), a.sin(), 0.0);
        let low = profile(NECK + 0.05);
        let on = side * low.1 + DVec3::Z * (neck_z + low.0);
        m.wire(on, side * lr + DVec3::Z * load, 0.06, 0.0);
    }
    let b = basket / 2.0;
    for (x, y) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        let corner = DVec3::new(x * b, y * b, basket);
        let at = DVec3::new(x, y, 0.0).normalize() * lr + DVec3::Z * load;
        m.wire(at, corner, 0.07, 0.0);
    }
    let corners = |z: f64| {
        vec![
            DVec3::new(-b, -b, z),
            DVec3::new(b, -b, z),
            DVec3::new(b, b, z),
            DVec3::new(-b, b, z),
        ]
    };
    m.cap(&corners(0.0));
    m.rings(&[corners(0.0), corners(basket)]);
    out.append(m.finish());
    (out, DVec3::new(b * 1.4, 0.0, basket * 1.2))
}

/// A dirigible's proportions.
#[derive(Debug, Clone, Copy)]
struct Dirigible {
    length: f64,
    /// The hull's greatest radius.
    radius: f64,
}

impl Dirigible {
    fn random(rng: &mut fastrand::Rng) -> Dirigible {
        let length = range(rng, DIRIGIBLE_LENGTH);
        Dirigible {
            length,
            radius: length * range(rng, (0.14, 0.155)),
        }
    }

    /// The hull's radius `s` of the way from tail (0) to nose (1): a
    /// modern blimp's, widest a little ahead of the middle, a round nose,
    /// a longer taper to a pointed tail.
    fn hull(&self, s: f64) -> f64 {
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

    /// The point on the hull `s` of the way from tail to nose.
    fn y(&self, s: f64) -> f64 {
        (s - 0.5) * self.length
    }
}

/// A modern blimp and its navigation lamps (point, colour: 0 white, 1
/// red, 2 green): a short, fat white hull, four big tail fins in a cross,
/// a small gondola close under the hull with windows lit after sunset and
/// an engine on either side.  The hull's axis is at z = 0.
fn dirigible(d: &Dirigible) -> (MeshData, Vec<(DVec3, u32)>) {
    let mut hull = Mesh::new(HULL_SHADE);
    const SIDES: usize = 24;
    let section = |s: f64| -> Vec<DVec3> {
        let r = d.hull(s).max(0.02);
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
    // Four square-cut fins at the tail: top, bottom, port, starboard.
    let (root0, root1, tip0, tip1) = (0.06, 0.24, 0.06, 0.2);
    let span = d.radius * 0.75;
    for dir in [DVec3::Z, -DVec3::Z, DVec3::X, -DVec3::X] {
        let root = |s: f64| DVec3::new(0.0, d.y(s), 0.0) + dir * d.hull(s) * 0.95;
        let tip = |s: f64| DVec3::new(0.0, d.y(s), 0.0) + dir * (d.hull(root0 + 0.05) + span);
        hull.quad([root(root0), root(root1), tip(tip1), tip(tip0)]);
    }
    let mut out = hull.finish();
    // The gondola, close under the hull ahead of the middle.
    let mut gondola = Mesh::new(GONDOLA_SHADE);
    let (g0, g1) = (d.y(0.5), d.y(0.68));
    let top = -d.hull(0.6) * 0.9;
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

/// How a craft goes.
#[derive(Debug, Clone)]
enum Course {
    /// Drifting along a line from `from` along `along`, `span` metres long,
    /// starting `start` metres along; past the end it drifts on until out
    /// of sight, then comes round again from the start once that is out of
    /// sight too, `shift` metres back.
    Drift {
        from: DVec2,
        along: DVec2,
        span: f64,
        start: f64,
        shift: f64,
    },
    /// Backwards round `way` (against the viewer), from `start` metres
    /// round it.
    Beside { way: Way, start: f64 },
}

/// One craft on its course.
#[derive(Debug, Clone)]
struct Flight {
    model: usize,
    course: Course,
    speed: f64,
    height: f64,
    /// Rising and sinking: (amplitude in metres, period in seconds, phase).
    bob: (f64, f64, f64),
    /// A balloon's slow turn about its rope, radians a second.
    spin: f64,
    heading: f64,
    /// Past its line's end and out of sight, waiting to come round again.
    gone: bool,
}

/// Balloons drifting with one wind over a level centred on `centre` and
/// reaching `reach` metres from it, each on its own line across it (from
/// `beyond` metres past the level's edge to as far past the other, their
/// lines spread `aside` metres either side of its centre), their
/// baskets `height` metres up, rising and sinking by `bob` metres; spread
/// out along their lines, so that one is usually near.
fn drift(
    rng: &mut fastrand::Rng,
    centre: DVec2,
    reach: f64,
    (beyond, aside): (f64, f64),
    height: (f64, f64),
    bob: (f64, f64),
) -> Vec<Flight> {
    let wind = DVec2::from_angle(rng.f64() * TAU);
    let span = 2.0 * (reach + beyond);
    (0..BALLOONS)
        .map(|k| {
            let aside = aside * (2.0 * (k as f64 + rng.f64()) / BALLOONS as f64 - 1.0);
            let start = span * (k as f64 + 0.3 * rng.f64()) / BALLOONS as f64 + span * 0.25;
            Flight {
                model: k,
                course: Course::Drift {
                    from: centre - wind * span / 2.0 + wind.perp() * aside,
                    along: wind,
                    span,
                    start,
                    shift: 0.0,
                },
                speed: range(rng, BALLOON_SPEED),
                height: range(rng, height),
                bob: (range(rng, bob), range(rng, (60.0, 120.0)), rng.f64() * TAU),
                spin: range(rng, (-0.02, 0.02)),
                heading: rng.f64() * TAU,
                gone: false,
            }
        })
        .collect()
}

/// The dirigible's way round the loop `road`: out beside it on the loop's
/// outside (the sea's side on the coast), swinging nearer and farther.
fn beside(road: &Road, rng: &mut fastrand::Rng) -> Way {
    let length = road.length().max(1.0);
    let n = ((length / DIRIGIBLE_STEP) as usize).max(16);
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
    let raw: Vec<DVec2> = (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let k = 0.5 + 0.5 * (t * length / DIRIGIBLE_SWAY * TAU + sway).sin();
            let off = DIRIGIBLE_OFF.0 + (DIRIGIBLE_OFF.1 - DIRIGIBLE_OFF.0) * k;
            points[i] + road.normal(t) * out * off
        })
        .collect();
    Way::new(&raw, ((DIRIGIBLE_SMOOTH / DIRIGIBLE_STEP) as usize).max(1))
}

/// The colour number that marks a balloon's lantern among a model's
/// lamps.
const HANGING: u32 = u32::MAX;
/// The colour number that marks a hot-air balloon's burner flame.
const BURNER: u32 = u32::MAX - 3;
/// The colour numbers of a red beacon flashing once a second, and of a
/// white strobe flashing twice in quick succession.
const BEACON: u32 = u32::MAX - 1;
const STROBE: u32 = u32::MAX - 2;
/// How long a beacon's flash lasts, of its second; a strobe's cycle and
/// its two flashes' starts and length, seconds.
const BEACON_ON: f64 = 0.15;
const STROBE_CYCLE: f64 = 1.3;
const STROBE_FLASHES: [f64; 2] = [0.0, 0.16];
const STROBE_ON: f64 = 0.05;

/// Everything flying over a level.
#[derive(Debug, Clone)]
pub struct Air {
    craft: Craft,
    flights: Vec<Flight>,
    /// Robur's Albatross, now and then, over the railway.
    albatross: Option<albatross::Albatross>,
    /// The helicopter and airliners over the City.
    skyline: Option<skyline::Skyline>,
    time: f64,
    /// Where the viewer is and which way they look (unit), if known.
    eye: Option<(DVec2, DVec2)>,
    /// Each model's lamps, in its own frame.
    lamps_of: Vec<Vec<(DVec3, u32)>>,
    /// The size of each model's lamps, metres.
    lamp_sizes: Vec<f32>,
    /// The lamps where they are now.
    lamps: Vec<Star>,
}

impl Air {
    /// What flies over the level whose main road is `road`, the same for
    /// the same `seed`.
    pub fn new(craft: Craft, road: &Road, seed: u64) -> Air {
        let mut rng = fastrand::Rng::with_seed(seed ^ 0xA1F7);
        let points: Vec<DVec2> = (0..256).map(|i| road.point(f64::from(i) / 256.0)).collect();
        let centre = points.iter().copied().sum::<DVec2>() / points.len() as f64;
        let reach = points
            .iter()
            .map(|p| p.distance(centre))
            .fold(0.0, f64::max);
        let (flights, lamps_of) = match craft {
            Craft::Balloon => {
                // The same models as build_models, for their lanterns.
                let lanterns: Vec<DVec3> = (0..BALLOONS)
                    .map(|_| {
                        let r = range(&mut rng, ENVELOPE);
                        balloon(r, &mut rng).1
                    })
                    .collect();
                let flights = drift(
                    &mut rng,
                    centre,
                    reach,
                    (BALLOON_BEYOND, BALLOON_ASIDE),
                    BALLOON_HEIGHT,
                    (8.0, 20.0),
                );
                (
                    flights,
                    lanterns.into_iter().map(|b| vec![(b, HANGING)]).collect(),
                )
            }
            Craft::HotAir => {
                // The same models as build_models, for their burners and
                // the dirigible's proportions.
                // No lamps on a balloon as it is; its burner's flame on it
                // lit by the burner.
                let flames: Vec<DVec3> = (0..BALLOONS)
                    .map(|_| {
                        let r = hot_air::radius(&mut rng);
                        hot_air::balloon(r, &mut rng).2
                    })
                    .collect();
                let d = Dirigible::random(&mut rng);
                let mut lamps = vec![Vec::new(); BALLOONS];
                lamps.push(dirigible(&d).1);
                lamps.extend(flames.into_iter().map(|f| vec![(f, BURNER)]));
                let mut flights = drift(
                    &mut rng,
                    centre,
                    reach,
                    HOT_AIR_SPREAD,
                    HOT_AIR_HEIGHT,
                    HOT_AIR_BOB,
                );
                let way = beside(road, &mut rng);
                let start = rng.f64() * way.length();
                flights.push(Flight {
                    model: BALLOONS,
                    course: Course::Beside { way, start },
                    speed: range(&mut rng, DIRIGIBLE_SPEED),
                    height: range(&mut rng, DIRIGIBLE_HEIGHT),
                    bob: (
                        range(&mut rng, (2.0, 4.0)),
                        range(&mut rng, (40.0, 80.0)),
                        rng.f64() * TAU,
                    ),
                    spin: 0.0,
                    heading: 0.0,
                    gone: false,
                });
                (flights, lamps)
            }
            Craft::City => (Vec::new(), Vec::new()),
        };
        let mut lamps_of = lamps_of;
        let mut lamp_sizes = vec![NAV_LAMP; lamps_of.len()];
        let skyline = (craft == Craft::City).then(|| {
            for (lamps, size) in skyline::lamps() {
                lamps_of.push(lamps);
                lamp_sizes.push(size);
            }
            skyline::Skyline::new(road, centre, reach, seed)
        });
        let albatross = (craft == Craft::Balloon).then(|| {
            let lanterns = albatross::model(0).1;
            lamps_of.extend(
                (0..albatross::FRAMES).map(|_| lanterns.iter().map(|&p| (p, HANGING)).collect()),
            );
            albatross::Albatross::new(road, seed)
        });
        lamp_sizes.resize(lamps_of.len(), NAV_LAMP);
        let mut air = Air {
            craft,
            flights,
            albatross,
            skyline,
            time: 0.0,
            eye: None,
            lamps_of,
            lamp_sizes,
            lamps: Vec::new(),
        };
        air.place_lamps();
        air
    }

    /// Tell where the viewer is and the way they look, so that balloons
    /// leave and come round again only out of their sight.
    pub fn watch(&mut self, at: DVec2, heading: f64) {
        self.eye = Some((at, DVec2::from_angle(heading)));
    }

    /// Advance `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        self.time += dt;
        let eye = self.eye;
        // Without a viewer everything is out of sight.
        let hidden = |p: DVec2| {
            eye.is_none_or(|(at, look)| (p - at).dot(look) < 0.0 || p.distance(at) > OUT_OF_SIGHT)
        };
        for f in &mut self.flights {
            let Course::Drift {
                from,
                along,
                span,
                start,
                ref mut shift,
            } = f.course
            else {
                continue;
            };
            let s = start + f.speed * self.time - *shift;
            if !f.gone && s > span && hidden(from + along * s) {
                f.gone = true;
            }
            if f.gone && hidden(from) {
                f.gone = false;
                *shift += s;
            }
        }
        self.place_lamps();
    }

    /// The craft's navigation lamps where they are now.
    pub fn lamps(&self) -> &[Star] {
        &self.lamps
    }

    fn place_lamps(&mut self) {
        let mut lamps = std::mem::take(&mut self.lamps);
        lamps.clear();
        for (model, pose, glow) in self.instances() {
            let m = crate::camera::car_model(&pose);
            let size = self.lamp_sizes.get(model).copied().unwrap_or(NAV_LAMP);
            let beacon = self.time.fract() < BEACON_ON;
            let phase = self.time.rem_euclid(STROBE_CYCLE);
            let strobe = STROBE_FLASHES
                .iter()
                .any(|&s| (s..s + STROBE_ON).contains(&phase));
            if let Some(own) = self.lamps_of.get(model) {
                lamps.extend(own.iter().filter_map(|&(p, c)| {
                    let at = m.transform_point3(p);
                    match c {
                        HANGING => Some(Star::lantern(at, LANTERN)),
                        BURNER => (glow > 0.02).then(|| Star::lantern(at, FLAME * glow)),
                        BEACON => beacon.then(|| Star::lamp(at, size, 1)),
                        STROBE => strobe.then(|| Star::lamp(at, size * 1.4, 0)),
                        c => Some(Star::lamp(at, size, c)),
                    }
                }));
            }
        }
        self.lamps = lamps;
    }

    /// Where `flight` is `time` seconds in, and which way it heads.
    fn at(flight: &Flight, time: f64) -> (DVec2, f64) {
        match flight.course {
            Course::Drift {
                from,
                along,
                start,
                shift,
                ..
            } => {
                let s = start + flight.speed * time - shift;
                (from + along * s, flight.heading + flight.spin * time)
            }
            Course::Beside { ref way, start } => way.place(start - flight.speed * time),
        }
    }

    /// Every model to draw now: an index into [`build_models`] and its
    /// pose.
    pub fn poses(&self) -> Vec<(usize, Pose)> {
        self.instances()
            .into_iter()
            .map(|(model, pose, _)| (model, pose))
            .collect()
    }

    /// [`Self::poses`] with how strongly each glows from inside, 0 to 1
    /// (a hot-air balloon's burner; 0 for the rest).
    pub fn instances(&self) -> Vec<(usize, Pose, f32)> {
        self.flights
            .iter()
            .filter(|f| !f.gone)
            .map(|f| {
                let (at, heading) = Air::at(f, self.time);
                let (amp, period, phase) = f.bob;
                let wave = TAU * self.time / period + phase;
                let mut pose = Pose {
                    height: f.height + amp * wave.sin(),
                    ..Pose::new(at, heading)
                };
                let mut model = f.model;
                let mut glow = 0.0;
                if self.craft == Craft::HotAir {
                    if model == BALLOONS {
                        // Nosing gently up and down as it rises and sinks.
                        pose.climb = 0.02 * wave.cos();
                    } else {
                        glow = hot_air::burner(model, self.time) as f32;
                        if glow > 0.0 {
                            // Lit by its burner while it fires.
                            model += BALLOONS + 1;
                        }
                    }
                }
                (model, pose, glow)
            })
            .chain(self.albatross.as_ref().map(|a| {
                let (at, heading, height, roll, frame) = a.at(self.time);
                let pose = Pose {
                    height,
                    roll,
                    ..Pose::new(at, heading)
                };
                (BALLOONS + frame, pose, 0.0)
            }))
            .chain(self.skyline.iter().flat_map(|sky| {
                sky.places(self.time).into_iter().map(|p| {
                    let pose = Pose {
                        height: p.height,
                        roll: p.roll,
                        climb: p.climb,
                        ..Pose::new(p.at, p.heading)
                    };
                    (p.model, pose, 0.0)
                })
            }))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(name: &str) -> Level {
        Level::builtin(name).unwrap().unwrap()
    }

    #[test]
    fn each_open_level_gets_its_own_craft() {
        assert_eq!(craft(&level("TrainTracks")), Some(Craft::Balloon));
        assert_eq!(craft(&level("Overpass")), Some(Craft::HotAir));
        assert_eq!(craft(&level("CliffsideBeach")), Some(Craft::HotAir));
        assert_eq!(craft(&level("City")), Some(Craft::City));
        assert_eq!(craft(&level("IndustrialZone")), None);
    }

    #[test]
    fn craft_fly_high_above_and_keep_moving() {
        for (name, kind) in [
            ("TrainTracks", Craft::Balloon),
            ("Overpass", Craft::HotAir),
            ("CliffsideBeach", Craft::HotAir),
        ] {
            for seed in [1, 7] {
                let models = level(name).model(seed).unwrap();
                let road = models.main_road();
                let built = build_models(kind, seed);
                let mut air = Air::new(kind, road, seed);
                let start = air.poses();
                assert!(!start.is_empty());
                let mut minute = Vec::new();
                for k in 0..600 {
                    air.step(1.0);
                    if k == 59 {
                        minute = air.poses();
                    }
                    for (m, pose) in air.poses() {
                        assert!(m < built.len(), "{name}: model {m}");
                        assert!(pose.height > 40.0, "{name}: {} m up", pose.height);
                    }
                }
                // A minute on, each has moved on at its speed.
                for ((_, a), (_, b)) in start.iter().zip(minute) {
                    assert!(a.position.distance(b.position) > 150.0, "{name} moves");
                }
                // The dirigible keeps beside the road all the way round,
                // above the balloons.
                // (Overpass's road crosses itself, so there it passes over
                // the road now and then, high above.)
                if kind == Craft::HotAir {
                    let line = crate::shapes::Line::new(road);
                    let mut aside = 0;
                    for _ in 0..200 {
                        air.step(7.0);
                        for (m, pose) in air.poses() {
                            if m == BALLOONS {
                                let off = line.distance(pose.position);
                                assert!(off < 150.0, "{name}: {off} m off");
                                aside += usize::from(off > 30.0);
                                assert!(pose.height > 140.0);
                            } else {
                                assert!(pose.height < 105.0);
                            }
                        }
                    }
                    assert!(aside > 180, "{name}: beside the road {aside} of 200");
                }
            }
        }
    }

    #[test]
    fn balloons_leave_and_come_round_again_out_of_sight() {
        for (name, kind) in [
            ("TrainTracks", Craft::Balloon),
            ("Overpass", Craft::HotAir),
            ("CliffsideBeach", Craft::HotAir),
        ] {
            let models = level(name).model(3).unwrap();
            let road = models.main_road();
            let mut air = Air::new(kind, road, 3);
            let lap = road.length();
            let (mut left, mut came) = (0, 0);
            // Driving round at 25 m/s for two hours, watched each second.
            for k in 0..7200 {
                let along = (f64::from(k) * 25.0 / lap).fract();
                let at = road.point(along);
                let ahead = road.point((along + 0.001).fract()) - at;
                air.watch(at, ahead.y.atan2(ahead.x));
                let look = ahead.normalize();
                let seen = |p: DVec2| (p - at).dot(look) > 0.0 && p.distance(at) < OUT_OF_SIGHT;
                let before: Vec<(bool, DVec2)> = air
                    .flights
                    .iter()
                    .map(|f| (f.gone, Air::at(f, air.time).0))
                    .collect();
                air.step(1.0);
                for (f, &(gone, was)) in air.flights.iter().zip(&before) {
                    if !gone && f.gone {
                        left += 1;
                        assert!(!seen(was), "{name}: a balloon vanished in sight");
                    }
                    if gone && !f.gone {
                        came += 1;
                        assert!(
                            !seen(Air::at(f, air.time).0),
                            "{name}: one appeared in sight"
                        );
                    }
                }
            }
            assert!(
                left > 1 && came > 1,
                "{name}: {left} left, {came} came round"
            );
        }
    }

    #[test]
    fn a_dirigible_carries_lit_windows_and_its_lamps() {
        let mut rng = fastrand::Rng::with_seed(3);
        let d = Dirigible::random(&mut rng);
        let (mesh, lamps) = dirigible(&d);
        assert!(mesh.vertices.iter().any(|v| v.blink == WINDOW_BLINK));
        let colours: Vec<u32> = lamps.iter().map(|&(_, c)| c).collect();
        for c in [0, 1, 2] {
            assert!(colours.contains(&c));
        }
        // Red to port (-x), green to starboard.
        for &(p, c) in &lamps {
            match c {
                1 => assert!(p.x < 0.0),
                2 => assert!(p.x > 0.0),
                _ => {}
            }
        }
        let mut air = Air::new(
            Craft::HotAir,
            level("Overpass").model(1).unwrap().main_road(),
            1,
        );
        // Its lamps, and now and then a burner's flame.
        let mut flames = 0;
        for _ in 0..600 {
            air.step(1.0);
            let n = air.lamps().len();
            assert!((lamps.len()..=lamps.len() + BALLOONS).contains(&n));
            flames += n - lamps.len();
        }
        assert!(flames > 100, "{flames}");
    }

    #[test]
    fn balloons_hang_their_baskets_under_striped_envelopes() {
        for seed in [1, 7] {
            for m in build_models(Craft::Balloon, seed)
                .into_iter()
                .take(BALLOONS)
            {
                let v = &m.opaque.vertices;
                let low = v.iter().map(|v| v.pos[2]).fold(f32::MAX, f32::min);
                let high = v.iter().map(|v| v.pos[2]).fold(0.0, f32::max);
                assert!(low.abs() < 1e-3, "the basket's floor at 0: {low}");
                assert!(high > 20.0, "the envelope's top at {high} m");
                // Two or three stripe colours, all of them known.
                let mut stripes: Vec<u32> = v
                    .iter()
                    .filter(|v| v.blink > 0.0)
                    .map(|v| (v.blink * 255.0).round() as u32)
                    .collect();
                stripes.sort_unstable();
                stripes.dedup();
                assert!((2..=3).contains(&stripes.len()), "{stripes:?}");
                assert!(
                    stripes
                        .iter()
                        .all(|&k| (240..240 + STRIPES as u32).contains(&k))
                );
            }
        }
    }

    #[test]
    fn each_balloon_carries_its_lantern() {
        let road = level("TrainTracks").model(1).unwrap();
        let air = Air::new(Craft::Balloon, road.main_road(), 1);
        // And the Albatross's two, at its bow and stern, always aloft.
        assert_eq!(air.lamps().len(), BALLOONS + 2);
    }
}
