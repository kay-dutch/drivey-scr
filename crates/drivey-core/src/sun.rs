//! Where the sun stands, for the Cartoon look.
//!
//! The place comes from the computer's time zone name (the coordinates of
//! the zone's city, from a built-in table), never from location services.
//! City accuracy is plenty: across a time zone, sunrise moves by minutes.

/// The sun as seen from a place at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunPos {
    /// Height above the horizon in degrees, negative below it.
    pub elevation: f64,
    /// Hour angle in degrees, -180 to 180: negative before local solar
    /// noon (the sun rising), positive after it (setting).
    pub hour_angle: f64,
}

/// Seconds from 1970-01-01 to 2000-01-01 12:00 UTC (the J2000 epoch).
const J2000_UNIX: f64 = 946_728_000.0;

/// The sun at `unix` seconds (UTC) seen from `lat`, `lon` in degrees,
/// north and east positive.  The usual low-precision almanac formulas,
/// good to about a hundredth of a degree for centuries around 2000.
pub fn position(unix: f64, lat: f64, lon: f64) -> SunPos {
    let d = (unix - J2000_UNIX) / 86_400.0;
    let mean_anomaly = (357.529 + 0.985_600_28 * d).to_radians();
    let mean_longitude = 280.459 + 0.985_647_36 * d;
    let ecliptic_longitude =
        (mean_longitude + 1.915 * mean_anomaly.sin() + 0.020 * (2.0 * mean_anomaly).sin())
            .to_radians();
    let obliquity = (23.439 - 0.000_000_36 * d).to_radians();
    let right_ascension = (obliquity.cos() * ecliptic_longitude.sin())
        .atan2(ecliptic_longitude.cos())
        .to_degrees();
    let declination = (obliquity.sin() * ecliptic_longitude.sin()).asin();
    let sidereal = (18.697_374_558 + 24.065_709_824_419_08 * d) * 15.0;
    let hour_angle = (sidereal + lon - right_ascension + 180.0).rem_euclid(360.0) - 180.0;
    let (lat, h) = (lat.to_radians(), hour_angle.to_radians());
    let elevation = (lat.sin() * declination.sin() + lat.cos() * declination.cos() * h.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    SunPos {
        elevation,
        hour_angle,
    }
}

/// Latitude and longitude of a time zone's city, by its tz database name
/// (`Europe/London`), including old names systems still report.
pub fn zone_place(zone: &str) -> Option<(f64, f64)> {
    let zone = zone.trim();
    if zone.is_empty() {
        return None;
    }
    include_str!("zones.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| {
            let mut it = l.split(' ');
            if it.next()? != zone {
                return None;
            }
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
}

/// Latitude and longitude for a Windows time zone name (`GMT Standard
/// Time`), through the tz name of its main city.
pub fn windows_zone_place(name: &str) -> Option<(f64, f64)> {
    let name = name.trim();
    include_str!("windows_zones.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| l.split_once('=').filter(|(w, _)| *w == name))
        .and_then(|(_, zone)| zone_place(zone))
}

/// A place to use when the time zone name is unknown: the meridian of the
/// UTC offset (hours, east positive) on the equator, where every day of
/// the year has about twelve hours of light: a plain day, never one of
/// the wrong season or hemisphere.
pub fn offset_place(utc_offset_hours: f64) -> (f64, f64) {
    (
        0.0,
        (utc_offset_hours * 15.0 + 180.0).rem_euclid(360.0) - 180.0,
    )
}

/// Days from 1970-01-01 to the given proleptic Gregorian date.
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The proleptic Gregorian (year, month, day) of a day counted from
/// 1970-01-01, the inverse of [`days_from_civil`].
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The moment of the day starting at `midnight` (unix seconds, local
/// midnight) that `time` holds, seen from `lat`, `lon`: the sun 2° under
/// the horizon rising (dawn), at its highest (midday), 2° up setting
/// (sunset), 4° under setting (dusk), 6° under setting with every light
/// on (the original's), or at its lowest (night).  Where the sun never
/// crosses that height that day (near the poles), a plain hour instead:
/// 6, 18, 19:30 or 20 o'clock.  `None` for the real time of day.
pub fn held_moment(
    time: crate::settings::TimeOfDay,
    midnight: f64,
    lat: f64,
    lon: f64,
) -> Option<f64> {
    use crate::settings::TimeOfDay;
    const STEP: f64 = 120.0;
    let samples: Vec<(f64, f64)> = (0..=(86_400.0 / STEP) as usize)
        .map(|i| {
            let t = midnight + i as f64 * STEP;
            (t, position(t, lat, lon).elevation)
        })
        .collect();
    let extreme = |highest: bool| {
        samples
            .iter()
            .copied()
            .reduce(|a, b| if (b.1 > a.1) == highest { b } else { a })
            .map(|(t, _)| t)
    };
    // Where the sun crosses `height`, going up or down, else `hour`.
    let crossing = |height: f64, rising: bool, hour: f64| {
        samples
            .windows(2)
            .find(|w| {
                let (a, b) = (w[0].1 - height, w[1].1 - height);
                if rising {
                    a < 0.0 && b >= 0.0
                } else {
                    a > 0.0 && b <= 0.0
                }
            })
            .map(|w| {
                let f = (height - w[0].1) / (w[1].1 - w[0].1);
                w[0].0 + f * STEP
            })
            .unwrap_or(midnight + hour * 3600.0)
    };
    match time {
        TimeOfDay::Clock => None,
        TimeOfDay::Dawn => Some(crossing(-2.0, true, 6.0)),
        TimeOfDay::Midday => extreme(true),
        TimeOfDay::Sunset => Some(crossing(2.0, false, 18.0)),
        TimeOfDay::Dusk => Some(crossing(-4.0, false, 19.5)),
        TimeOfDay::Original => Some(crossing(-6.0, false, 20.0)),
        TimeOfDay::Night => extreme(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unix(y: i64, mo: u32, d: u32, h: f64) -> f64 {
        days_from_civil(y, mo, d) as f64 * 86_400.0 + h * 3600.0
    }

    /// The first UTC hour from `from` on, to the minute, at which the sun
    /// crosses the standard sunrise/sunset height (-0.833 degrees) going
    /// up or down.
    fn crossing(y: i64, mo: u32, d: u32, place: (f64, f64), rising: bool, from: f64) -> f64 {
        let e = |h: f64| position(unix(y, mo, d, h), place.0, place.1).elevation + 0.833;
        let mut found = None;
        for m in (from * 60.0) as i32..(48 * 60) {
            let (a, b) = (m as f64 / 60.0, (m + 1) as f64 / 60.0);
            if (rising && e(a) < 0.0 && e(b) >= 0.0) || (!rising && e(a) >= 0.0 && e(b) < 0.0) {
                found = Some(a);
                break;
            }
        }
        found.expect("the sun crosses the horizon")
    }

    #[test]
    fn civil_days() {
        for days in (-800_000..800_000).step_by(997) {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
        assert_eq!(civil_from_days(days_from_civil(2026, 3, 1)), (2026, 3, 1));
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 1, 1), 10_957);
        assert_eq!(days_from_civil(2026, 3, 1), 20_513);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
    }

    #[test]
    fn sunrise_and_sunset_match_the_almanac() {
        let london = zone_place("Europe/London").unwrap();
        // London at the solstices, in UTC: 03:43 to 20:21 in June, 08:04
        // to 15:53 in December.
        let near = |got: f64, h: f64, m: f64| (got - (h + m / 60.0)).abs() < 4.0 / 60.0;
        assert!(near(crossing(2026, 6, 21, london, true, 0.0), 3.0, 43.0));
        assert!(near(crossing(2026, 6, 21, london, false, 12.0), 20.0, 21.0));
        assert!(near(crossing(2026, 12, 21, london, true, 0.0), 8.0, 4.0));
        assert!(near(
            crossing(2026, 12, 21, london, false, 12.0),
            15.0,
            53.0
        ));
    }

    #[test]
    fn noon_height_follows_the_season_and_hemisphere() {
        let max = |mo, d, place: (f64, f64)| {
            (0..1440)
                .map(|m| position(unix(2026, mo, d, m as f64 / 60.0), place.0, place.1).elevation)
                .fold(f64::MIN, f64::max)
        };
        // At 40 N the noon sun stands 90 - 40 +- 23.44 degrees.
        assert!((max(6, 21, (40.0, 0.0)) - 73.44).abs() < 0.2);
        assert!((max(12, 21, (40.0, 0.0)) - 26.56).abs() < 0.2);
        // The south's summer is in December.
        let south = zone_place("America/Argentina/Buenos_Aires").unwrap();
        assert!(max(12, 21, south) > 75.0 && max(6, 21, south) < 33.0);
        // Polar night at Longyearbyen.
        assert!(max(12, 21, zone_place("Arctic/Longyearbyen").unwrap()) < -10.0);
    }

    #[test]
    fn hour_angle_is_negative_in_the_morning() {
        // 09:00 and 15:00 on the Greenwich meridian.
        assert!(position(unix(2026, 3, 1, 9.0), 51.5, 0.0).hour_angle < 0.0);
        assert!(position(unix(2026, 3, 1, 15.0), 51.5, 0.0).hour_angle > 0.0);
    }

    #[test]
    fn zones_and_fallback() {
        assert_eq!(zone_place("Europe/Kiev"), zone_place("Europe/Kyiv"));
        assert_eq!(zone_place("US/Eastern"), zone_place("America/New_York"));
        assert!(zone_place("Nowhere/Atlantis").is_none());
        assert!(zone_place("").is_none());
        assert_eq!(offset_place(-5.0), (0.0, -75.0));
        assert_eq!(offset_place(13.0), (0.0, -165.0));
        assert_eq!(
            windows_zone_place("Eastern Standard Time"),
            zone_place("America/New_York")
        );
        assert_eq!(
            windows_zone_place("W. Europe Standard Time"),
            zone_place("Europe/Berlin")
        );
        assert_eq!(
            windows_zone_place("India Standard Time"),
            zone_place("Asia/Kolkata")
        );
        assert!(windows_zone_place("UTC").is_none());
        // Every Windows name leads to a city in the table.
        for line in include_str!("windows_zones.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
        {
            if let Some((win, _)) = line.split_once('=') {
                assert!(windows_zone_place(win).is_some(), "{win}");
            }
        }
    }

    #[test]
    fn the_fallback_day_is_plain_all_year() {
        // On the equator: about twelve hours of light in June and December.
        let light = |mo, d| {
            (0..1440)
                .filter(|m| position(unix(2026, mo, d, *m as f64 / 60.0), 0.0, 0.0).elevation > 0.0)
                .count()
        };
        for (mo, d) in [(3, 20), (6, 21), (9, 23), (12, 21)] {
            assert!((light(mo, d) as i32 - 12 * 60).abs() < 15, "{mo}-{d}");
        }
    }

    #[test]
    fn each_held_time_of_day_puts_the_sun_where_it_belongs() {
        use crate::settings::TimeOfDay;
        // London, 1 March 2026 (local midnight is UTC midnight then).
        let midnight = days_from_civil(2026, 3, 1) as f64 * 86_400.0;
        let (lat, lon) = (51.5, -0.13);
        let at = |t: TimeOfDay| {
            let m = held_moment(t, midnight, lat, lon).unwrap();
            assert!((midnight..midnight + 86_400.0).contains(&m), "{t:?}");
            (m, position(m, lat, lon))
        };
        assert!(held_moment(TimeOfDay::Clock, midnight, lat, lon).is_none());
        let (dawn, sun) = at(TimeOfDay::Dawn);
        assert!((sun.elevation + 2.0).abs() < 0.2 && sun.hour_angle < 0.0);
        let (noon, sun) = at(TimeOfDay::Midday);
        assert!(sun.elevation > 25.0 && sun.hour_angle.abs() < 2.0);
        let (sunset, sun) = at(TimeOfDay::Sunset);
        assert!((sun.elevation - 2.0).abs() < 0.2 && sun.hour_angle > 0.0);
        let (dusk, sun) = at(TimeOfDay::Dusk);
        assert!((sun.elevation + 4.0).abs() < 0.2);
        let (original, sun) = at(TimeOfDay::Original);
        assert!((sun.elevation + 6.0).abs() < 0.2 && original > dusk);
        let (_, sun) = at(TimeOfDay::Night);
        assert!(sun.elevation < -30.0);
        assert!(dawn < noon && noon < sunset && sunset < dusk);
        // Svalbard in midsummer: the sun never sets, so plain hours.
        let june = days_from_civil(2026, 6, 21) as f64 * 86_400.0;
        let original = held_moment(TimeOfDay::Original, june, 78.2, 15.6).unwrap();
        assert_eq!(original, june + 20.0 * 3600.0);
    }
}
