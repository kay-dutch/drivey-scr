//! The night sky over the open roads: the real stars as they stand over
//! the time zone's city, turning through the night, a meteor now and then
//! (about one every five minutes), and on about one night in thirty a
//! comet that hangs in the sky all night.  Everything is a pure function
//! of the time and the place, like the weather's schedule.  The world's
//! north is +y and east +x.

use glam::{DVec2, DVec3};

use crate::mesh::{Star, StarKind};
use crate::weather::{Streak, smoothstep};

/// How far from the eye the sky's lights are drawn, metres: beyond every
/// cloud, so clouds and buildings hide them, and well inside the sky dome.
pub const DISTANCE: f64 = 8000.0;
/// Shade of the stars: past the palette's light end, halfway to white
/// (the shaders read a shade over 1 so), so they show on any night sky.
const STAR_SHADE: f32 = 1.5;
/// Shade of a meteor and the comet: nearly white.
const BRIGHT_SHADE: f32 = 1.9;
/// A meteor's width at [`DISTANCE`], metres.
const METEOR_WIDTH: f32 = 10.0;
/// Strokes along the comet's tail.
const TAIL_SEGMENTS: u32 = 16;
/// The tail's length at [`DISTANCE`], metres (about 12 degrees).
const TAIL_LENGTH: f64 = 1700.0;
/// The tail's width at the head and at its end, metres.
const TAIL_HEAD: f64 = 25.0;
const TAIL_END: f64 = 420.0;
/// Unix time of the J2000.0 epoch, 2000-01-01 12:00 UTC.
const J2000_UNIX: f64 = 946_728_000.0;
/// Meteors are planned in slots of this many seconds...
const METEOR_SLOT: f64 = 10.0;
/// ...each holding one with this chance: one every 300 s on average.
const METEOR_CHANCE: f64 = METEOR_SLOT / 300.0;
/// How often a night has a comet.
const COMET_CHANCE: f64 = 1.0 / 30.0;

/// A star: its direction from the eye, size (metres at [`DISTANCE`]) and
/// brightness 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyStar {
    /// Unit direction, z up.
    pub dir: DVec3,
    /// Size at [`DISTANCE`], metres.
    pub size: f64,
    /// Brightness 0..1.
    pub bright: f64,
}

/// The catalogue: right ascension and declination (radians, J2000) and
/// visual magnitude of every star brighter than 5.0 (`stars.txt`, from
/// the HYG database).
fn catalogue() -> &'static [(f64, f64, f64)] {
    static STARS: std::sync::OnceLock<Vec<(f64, f64, f64)>> = std::sync::OnceLock::new();
    STARS.get_or_init(|| {
        include_str!("stars.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut it = l.split(' ').map(str::parse::<f64>);
                let (ra, dec, mag) = (it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?);
                Some((ra.to_radians(), dec.to_radians(), mag))
            })
            .collect()
    })
}

/// Where a star at right ascension `ra` and declination `dec` (radians)
/// stands at `unix` seen from `lat`, `lon` (degrees, north and east
/// positive): a unit direction, east +x, north +y, up +z.
pub fn place(ra: f64, dec: f64, unix: f64, lat: f64, lon: f64) -> DVec3 {
    let d = (unix - J2000_UNIX) / 86_400.0;
    // Greenwich mean sidereal time, as for the sun.
    let sidereal = ((18.697_374_558 + 24.065_709_824_419_08 * d) * 15.0).to_radians();
    let hour_angle = sidereal + lon.to_radians() - ra;
    let lat = lat.to_radians();
    DVec3::new(
        -dec.cos() * hour_angle.sin(),
        dec.sin() * lat.cos() - dec.cos() * lat.sin() * hour_angle.cos(),
        dec.sin() * lat.sin() + dec.cos() * lat.cos() * hour_angle.cos(),
    )
}

/// The stars above the horizon at `unix` from `lat`, `lon` (degrees): the
/// brighter the bigger, all dimmed a little close to the horizon, as
/// through more air.
pub fn stars(unix: f64, lat: f64, lon: f64) -> Vec<SkyStar> {
    catalogue()
        .iter()
        .filter_map(|&(ra, dec, mag)| {
            let dir = place(ra, dec, unix, lat, lon);
            if dir.z <= 0.0 {
                return None;
            }
            // Magnitude 0.5 and brighter (Sirius, Vega, Rigel...) is 1,
            // the faintest (5.0) nearly 0; even those stay easy to see.
            let b = ((5.2 - mag) / 4.7).clamp(0.0, 1.0);
            let air = 0.4 + 0.6 * smoothstep(0.0, 0.15, dir.z);
            Some(SkyStar {
                dir,
                size: 12.0 + 28.0 * b,
                bright: (0.5 + 0.5 * b.sqrt()) * air,
            })
        })
        .collect()
}

/// A meteor: it crosses from `from` to `to` (unit directions) between
/// `start` and `start + duration` (unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meteor {
    /// When it appears.
    pub start: f64,
    /// How long it lasts, seconds.
    pub duration: f64,
    /// Where it starts.
    pub from: DVec3,
    /// Where it burns out.
    pub to: DVec3,
}

/// The meteor in the sky at `unix`, if any.
pub fn meteor_at(unix: f64) -> Option<Meteor> {
    let slot = (unix / METEOR_SLOT).floor();
    let h = hash(slot as i64 as u64 ^ 0x3E7E_0A11);
    if unit(h, 0) >= METEOR_CHANCE {
        return None;
    }
    let duration = 0.5 + 0.5 * unit(h, 1);
    let start = slot * METEOR_SLOT + unit(h, 2) * (METEOR_SLOT - duration);
    // In the band of sky the camera sees, falling at a slant over 10 to
    // 18 degrees.
    let azimuth = unit(h, 3) * std::f64::consts::TAU;
    let elevation = (16.0 + 8.0 * unit(h, 4)).to_radians();
    let from = direction(azimuth, elevation);
    let side = if unit(h, 5) < 0.5 { -1.0 } else { 1.0 };
    let span = (10.0 + 8.0 * unit(h, 6)).to_radians();
    let to = direction(azimuth + side * span * 0.8, elevation - span * 0.6);
    (start..start + duration).contains(&unix).then_some(Meteor {
        start,
        duration,
        from,
        to,
    })
}

/// A comet: where its head is and which way its tail points (unit
/// directions).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Comet {
    /// The head's direction.
    pub head: DVec3,
    /// The tail's direction across the sky from the head: away from the
    /// set sun, so mostly up.
    pub tail: DVec3,
    /// How much the tail curves to one side, a fraction of its length at
    /// its end (signed).
    pub bend: f64,
    /// Its size, a factor on the tail's length and width and the head's
    /// size: 0.7..1.3.
    pub size: f64,
}

/// The comet of the night that `unix` falls in at longitude `lon`
/// (degrees east), if that night has one.  A night runs from local noon
/// to noon, so the comet stays put from dusk to dawn.
pub fn comet_at(unix: f64, lon: f64) -> Option<Comet> {
    let local = unix + lon * 240.0;
    let night = ((local - 43_200.0) / 86_400.0).floor();
    let h = hash(night as i64 as u64 ^ 0xC0_3E7);
    if unit(h, 0) >= COMET_CHANCE {
        return None;
    }
    let azimuth = unit(h, 1) * std::f64::consts::TAU;
    let elevation = (8.0 + 6.0 * unit(h, 2)).to_radians();
    let head = direction(azimuth, elevation);
    // Up across the sky, leaning to one side.
    let lean = (unit(h, 3) - 0.5) * 1.2;
    let up = DVec3::Z - head * head.z;
    let across = DVec3::Z.cross(head).normalize();
    let tail = (up.normalize() + across * lean).normalize();
    // Curving further the way it leans, like a scimitar.
    let bend = lean.signum() * (0.2 + 0.2 * unit(h, 4));
    let size = 0.7 + 0.6 * unit(h, 5);
    Some(Comet {
        head,
        tail,
        bend,
        size,
    })
}

/// A meteor or a comet wanted straight ahead, for checking them by eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// A meteor ahead every 4 seconds.
    Meteor,
    /// A comet.
    Comet,
}

/// This frame's stars, meteor and comet, seen from `eye` at `unix` from
/// longitude `lon`, `shown` 0..1 (night and a clear sky), or with `show`
/// one of them ahead of a car facing the heading given: the stars and the
/// comet's head into `stars`, the meteor and the comet's tail into
/// `streaks`.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    sky: &[SkyStar],
    eye: DVec3,
    unix: f64,
    lon: f64,
    shown: f64,
    show: Option<(Show, f64)>,
    stars: &mut Vec<Star>,
    streaks: &mut Vec<Streak>,
) {
    stars.clear();
    if shown <= 0.0 {
        return;
    }
    let at = |dir: DVec3| (eye + dir * DISTANCE).as_vec3().to_array();
    let star = |dir: DVec3, size: f64, alpha: f64, seed: f32| Star {
        pos: at(dir),
        size: size as f32,
        shade: STAR_SHADE,
        fade: 0.0,
        alpha: alpha as f32,
        kind: StarKind::Point as u8 as f32,
        angle: 0.0,
        seed,
        pad: [0.0; 2],
    };
    stars.extend(
        sky.iter()
            .enumerate()
            .map(|(i, s)| star(s.dir, s.size, s.bright * shown, i as f32)),
    );
    let (meteor, comet) = match show {
        Some((Show::Meteor, heading)) => (
            // One every 4 s, mid-flight on the whole seconds a fixed
            // test hour starts at, so a dump catches it.
            Some(Meteor {
                start: ((unix + 0.4) / 4.0).floor() * 4.0 - 0.4,
                duration: 0.8,
                from: direction(heading - 0.2, 0.35),
                to: direction(heading + 0.05, 0.17),
            }),
            None,
        ),
        Some((Show::Comet, heading)) => {
            let head = direction(heading + 0.15, 0.2);
            let up = (DVec3::Z - head * head.z).normalize();
            let side = DVec3::Z.cross(head).normalize();
            let tail = (up + side * 0.35).normalize();
            (
                None,
                Some(Comet {
                    head,
                    tail,
                    bend: 0.3,
                    size: 1.0,
                }),
            )
        }
        None => (meteor_at(unix), comet_at(unix, lon)),
    };
    if let Some(m) = meteor {
        let p = ((unix - m.start) / m.duration).clamp(0.0, 1.0);
        // A head racing ahead of a tail that grows; the streak fades in
        // from its tail, is brightest near the head, and fades out at the
        // head too, and the whole meteor flares and dies over its flight.
        let head = m.from.lerp(m.to, p).normalize();
        let tail = m.from.lerp(m.to, (p - 0.35).max(0.0)).normalize();
        let peak = tail.lerp(head, 0.75).normalize();
        let alpha = ((std::f64::consts::PI * p).sin() * shown) as f32;
        for (a, b, alpha_a, alpha_b) in [(tail, peak, 0.0, alpha), (peak, head, alpha, 0.0)] {
            streaks.push(Streak {
                soft: 0.6,
                size_b: METEOR_WIDTH,
                alpha_b,
                ..Streak::line(at(a), at(b), METEOR_WIDTH, BRIGHT_SHADE, alpha_a, 1.5)
            });
        }
    }
    if let Some(c) = comet {
        stars.push(Star {
            shade: BRIGHT_SHADE,
            ..star(c.head, 60.0 * c.size, shown, 0.0)
        });
        // A curved tail, widening from the head and fading out toward its
        // end, in short soft strokes joined end to end.
        let across = c.tail.cross(c.head).normalize();
        let length = TAIL_LENGTH * c.size;
        let point = |s: f64| {
            let p = c.head * DISTANCE + c.tail * (length * s) + across * (length * c.bend * s * s);
            at(p.normalize())
        };
        let width = |s: f64| ((TAIL_HEAD + (TAIL_END - TAIL_HEAD) * s.sqrt()) * c.size) as f32;
        let alpha = |s: f64| (0.85 * (1.0 - s).powf(1.6) * shown) as f32;
        for k in 0..TAIL_SEGMENTS {
            let (s0, s1) = (
                f64::from(k) / f64::from(TAIL_SEGMENTS),
                f64::from(k + 1) / f64::from(TAIL_SEGMENTS),
            );
            streaks.push(Streak {
                soft: 1.0,
                size_b: width(s1),
                alpha_b: alpha(s1),
                ..Streak::line(
                    point(s0),
                    point(s1),
                    width(s0),
                    BRIGHT_SHADE,
                    alpha(s0),
                    1.5,
                )
            });
        }
    }
}

/// The unit direction at `azimuth` (radians from +x) and `elevation`.
fn direction(azimuth: f64, elevation: f64) -> DVec3 {
    (DVec2::from_angle(azimuth) * elevation.cos()).extend(elevation.sin())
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

    /// Christmas Day 2026, 00:00 UTC.
    const DAY: f64 = 1_798_156_800.0;

    #[test]
    fn about_one_meteor_every_five_minutes() {
        let mut seen = 0;
        let mut last_start = f64::MIN;
        // A week, sampled every tenth of a second around each slot.
        for slot in 0..(7 * 86_400 / 10) {
            let t0 = DAY + f64::from(slot) * METEOR_SLOT;
            for k in 0..100 {
                if let Some(m) = meteor_at(t0 + f64::from(k) * 0.1)
                    && m.start != last_start
                {
                    seen += 1;
                    last_start = m.start;
                    assert!(m.from.z > m.to.z, "meteors fall");
                    assert!(m.to.z > 0.0, "and burn out above the horizon");
                }
            }
        }
        let per_hour = f64::from(seen) / (7.0 * 24.0);
        assert!((9.0..15.0).contains(&per_hour), "{per_hour} an hour");
    }

    #[test]
    fn comets_on_about_one_night_in_thirty_and_still_all_night() {
        let nights = (0..3000)
            .filter(|&n| comet_at(DAY + f64::from(n) * 86_400.0, 0.0).is_some())
            .count();
        assert!((60..150).contains(&nights), "{nights} comet nights of 3000");
        let night = (0..3000)
            .map(|n| DAY + f64::from(n) * 86_400.0)
            .find(|&t| comet_at(t, 0.0).is_some())
            .unwrap();
        // The same comet from evening to the next morning (local noon to
        // noon at longitude 0; DAY is midnight).
        let c = comet_at(night, 0.0).unwrap();
        for hours in [-11.0, -5.0, 5.0, 11.0] {
            assert_eq!(comet_at(night + hours * 3600.0, 0.0), Some(c));
        }
        assert!(
            c.head.z > 0.1 && c.tail.z > 0.0,
            "above the scenery, its tail up"
        );
    }

    #[test]
    fn each_comet_is_placed_and_sized_its_own_way() {
        let comets: Vec<Comet> = (0..3000)
            .filter_map(|n| comet_at(DAY + f64::from(n) * 86_400.0, 0.0))
            .collect();
        let spread = |f: &dyn Fn(&Comet) -> f64| {
            let (lo, hi) = comets
                .iter()
                .map(f)
                .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            hi - lo
        };
        assert!(spread(&|c| c.size) > 0.4, "sizes 0.7..1.3");
        assert!(comets.iter().all(|c| (0.7..1.3).contains(&c.size)));
        assert!(spread(&|c| c.head.y.atan2(c.head.x)) > 5.0, "all round");
        assert!(spread(&|c| c.head.z) > 0.05, "higher and lower");
        assert!(spread(&|c| c.bend) > 0.6, "bending either way");
    }

    /// Azimuth (degrees from north toward east) and altitude of `dir`.
    fn az_alt(dir: DVec3) -> (f64, f64) {
        (
            dir.x.atan2(dir.y).to_degrees().rem_euclid(360.0),
            dir.z.asin().to_degrees(),
        )
    }

    #[test]
    fn polaris_stands_due_north_at_the_latitude() {
        let polaris = (37.95_f64.to_radians(), 89.264_f64.to_radians());
        for (lat, lon) in [(34.05, -118.25), (52.37, 4.9), (64.1, -21.9)] {
            for hour in 0..24 {
                let (az, alt) = az_alt(place(
                    polaris.0,
                    polaris.1,
                    DAY + f64::from(hour) * 3600.0,
                    lat,
                    lon,
                ));
                assert!((alt - lat).abs() < 0.8, "{lat}: altitude {alt}");
                // It is 0.7° off the pole, so it swings a little more far north.
                assert!(az < 2.0 || az > 358.0, "{lat}: azimuth {az}");
            }
        }
    }

    #[test]
    fn orion_in_the_east_on_a_christmas_eve_evening_in_los_angeles() {
        // 2026-12-24 21:00 PST.  Local sidereal time is about 6 h at local
        // midnight near the December solstice, so about 3 h now, and
        // Betelgeuse (5 h 55 m, +7.4°) is some 3 h east of the meridian.
        let evening = 1_798_174_800.0;
        let (az, alt) = az_alt(place(
            88.79_f64.to_radians(),
            7.407_f64.to_radians(),
            evening,
            34.05,
            -118.25,
        ));
        assert!((95.0..130.0).contains(&az), "azimuth {az}");
        assert!((32.0..52.0).contains(&alt), "altitude {alt}");
        // And the catalogue has it, among some 800 stars up.
        let up = stars(evening, 34.05, -118.25);
        assert!((650..1000).contains(&up.len()), "{} stars up", up.len());
    }

    #[test]
    fn nothing_when_hidden() {
        let sky = stars(DAY, 34.05, -118.25);
        assert!(
            sky.iter()
                .all(|s| s.dir.z > 0.0 && (s.dir.length() - 1.0).abs() < 1e-9)
        );
        let (mut st, mut sk) = (Vec::new(), Vec::new());
        draw(&sky, DVec3::ZERO, DAY, 0.0, 0.0, None, &mut st, &mut sk);
        assert!(st.is_empty() && sk.is_empty());
        draw(&sky, DVec3::ZERO, DAY, 0.0, 1.0, None, &mut st, &mut sk);
        assert!(st.len() >= sky.len());
        let d = DVec3::from(st[0].pos.map(f64::from)).length();
        assert!((d - DISTANCE).abs() < 1.0);
    }
}
