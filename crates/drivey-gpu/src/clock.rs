//! The sun right now, for the Cartoon look, and the season, for the
//! weather.
//!
//! The place is the city of the computer's time zone (its name looked up
//! in a built-in table), or a plain equator day when the zone is unknown;
//! location services are never asked.  For renders,
//! `DRIVEY_ZONE` (a tz name), `DRIVEY_DATE` (`2026-03-01`), `DRIVEY_HOUR`
//! (local hour, e.g. `21.5`) and `DRIVEY_UTC_OFFSET` (hours) fix the
//! place and the moment.  The chosen time of day ([`hold`]) holds the sun
//! at a moment of today instead; the clock itself (meteors, the weather's
//! schedule, the City's clocks) keeps running.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use drivey_core::settings::TimeOfDay;
use drivey_core::sun::{self, SunPos};

/// The moment the sun is held at, when a time of day is chosen.
static HELD: Mutex<Option<f64>> = Mutex::new(None);
/// Whether the original's time of day is chosen: the levels' classic
/// colours.
static CLASSIC: AtomicBool = AtomicBool::new(false);

/// Hold the sun at `time` of today (or let it follow the clock), from now
/// on.  The `DRIVEY_HOUR` of renders still wins over it.
pub fn hold(time: TimeOfDay) {
    let (lat, lon) = *place();
    let offset = env("DRIVEY_UTC_OFFSET")
        .and_then(|o| o.parse::<f64>().ok())
        .unwrap_or_else(utc_offset_hours)
        * 3600.0;
    let real = real_unix();
    let midnight = ((real + offset) / 86_400.0).floor() * 86_400.0 - offset;
    let moment = sun::held_moment(time, midnight, lat, lon);
    if let Ok(mut held) = HELD.lock() {
        *held = moment;
    }
    CLASSIC.store(time == TimeOfDay::Original, Ordering::Relaxed);
    tracing::info!(?time, moment, "time of day");
}

/// The moment the sun is held at, if a time of day is chosen and no
/// render moment is fixed.
pub fn held() -> Option<f64> {
    if fixed().is_some() {
        return None;
    }
    HELD.lock().ok().and_then(|h| *h)
}

/// Whether the original's time of day is chosen, which the Cartoon look
/// shows in each level's classic colours.
pub fn classic() -> bool {
    CLASSIC.load(Ordering::Relaxed) && fixed().is_none()
}

/// Where the sun stands now, seen from the time zone's city: at the held
/// moment, if a time of day is chosen.
pub fn sun_now() -> SunPos {
    let (lat, lon) = *place();
    sun::position(held().unwrap_or_else(now_unix), lat, lon)
}

/// Latitude and longitude (degrees) the sun is judged from: the time
/// zone's city.
pub fn place_now() -> (f64, f64) {
    *place()
}

/// Seconds since 1970 (UTC) now, or the moment fixed for renders.
pub fn unix_now() -> f64 {
    now_unix()
}

/// Whether weather here and now falls as snow (see
/// [`drivey_core::weather::snows`]), by the time zone city's latitude and
/// the local date.
pub fn snows_now() -> bool {
    let (lat, _) = *place();
    let offset = env("DRIVEY_UTC_OFFSET")
        .and_then(|o| o.parse::<f64>().ok())
        .unwrap_or_else(utc_offset_hours);
    let day = ((now_unix() + offset * 3600.0) / 86_400.0).floor() as i64;
    let (_, month, day) = sun::civil_from_days(day);
    drivey_core::weather::snows(lat, month, day)
}

/// Whether today is one of the festive days (see
/// [`drivey_core::weather::festive`]), by the local date.
pub fn festive_now() -> bool {
    let offset = env("DRIVEY_UTC_OFFSET")
        .and_then(|o| o.parse::<f64>().ok())
        .unwrap_or_else(utc_offset_hours);
    let day = ((now_unix() + offset * 3600.0) / 86_400.0).floor() as i64;
    let (_, month, day) = sun::civil_from_days(day);
    drivey_core::weather::festive(month, day)
}

/// Minutes past local midnight now, for the City's clocks.
pub fn local_minutes() -> u32 {
    let offset = env("DRIVEY_UTC_OFFSET")
        .and_then(|o| o.parse::<f64>().ok())
        .unwrap_or_else(utc_offset_hours);
    (((now_unix() + offset * 3600.0) / 60.0).floor() as i64).rem_euclid(24 * 60) as u32
}

/// The place, worked out once: the city of the tz name, else of Windows'
/// own zone name, else the UTC offset's meridian on the equator.
fn place() -> &'static (f64, f64) {
    static PLACE: OnceLock<(f64, f64)> = OnceLock::new();
    PLACE.get_or_init(|| {
        let zone = env("DRIVEY_ZONE").or_else(system_zone);
        let by_name = zone.as_deref().and_then(sun::zone_place);
        let by_windows_name = || {
            let name = windows_zone_name()?;
            let place = sun::windows_zone_place(&name)?;
            tracing::info!(zone = name, "time of day: sun placed by Windows time zone");
            Some(place)
        };
        if by_name.is_none()
            && let Some(place) = by_windows_name()
        {
            return place;
        }
        match by_name {
            Some(place) => {
                tracing::info!(
                    zone = zone.as_deref(),
                    "time of day: sun placed by time zone"
                );
                place
            }
            None => {
                let offset = utc_offset_hours();
                tracing::info!(
                    zone = zone.as_deref(),
                    offset,
                    "time of day: sun placed by UTC offset"
                );
                sun::offset_place(offset)
            }
        }
    })
}

/// Seconds since 1970 (UTC), the real ones.
fn real_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The day (if given) and hour fixed by the `DRIVEY_` variables, if any.
fn fixed() -> Option<(Option<i64>, f64)> {
    static FIXED: OnceLock<Option<(Option<i64>, f64)>> = OnceLock::new();
    *FIXED.get_or_init(|| {
        let hour = env("DRIVEY_HOUR")?.parse::<f64>().ok()?.rem_euclid(24.0);
        let day = env("DRIVEY_DATE").and_then(|d| {
            let mut it = d.split('-').map(str::parse::<i64>);
            let (y, m, d) = (it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?);
            Some(sun::days_from_civil(
                y,
                u32::try_from(m).ok()?,
                u32::try_from(d).ok()?,
            ))
        });
        Some((day, hour))
    })
}

/// Seconds since 1970 (UTC), or the moment fixed by the `DRIVEY_` variables.
fn now_unix() -> f64 {
    let real = real_unix();
    let Some((day, hour)) = fixed() else {
        return real;
    };
    let offset = env("DRIVEY_UTC_OFFSET")
        .and_then(|o| o.parse::<f64>().ok())
        .unwrap_or_else(utc_offset_hours)
        * 3600.0;
    let day = day.unwrap_or(((real + offset) / 86_400.0).floor() as i64);
    day as f64 * 86_400.0 + hour * 3600.0 - offset
}

/// A non-empty environment variable.
fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// The system's tz name, such as `Europe/London`.
#[cfg(target_os = "macos")]
fn system_zone() -> Option<String> {
    Some(
        objc2_foundation::NSTimeZone::systemTimeZone()
            .name()
            .to_string(),
    )
}

/// The system's tz name: `TZ`, else where `/etc/localtime` points.
#[cfg(all(unix, not(target_os = "macos")))]
fn system_zone() -> Option<String> {
    if let Some(tz) = env("TZ") {
        return Some(tz.trim_start_matches(':').to_owned());
    }
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let link = link.to_string_lossy();
    Some(link.split_once("zoneinfo/")?.1.to_owned())
}

/// The system's tz name, from the ICU that ships with Windows 10 1903 and
/// later, loaded on demand so older systems still start.
#[cfg(windows)]
fn system_zone() -> Option<String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    type GetDefaultTimeZone = unsafe extern "C" fn(*mut u16, i32, *mut i32) -> i32;
    let dll: Vec<u16> = "icu.dll\0".encode_utf16().collect();
    // SAFETY: the name is a NUL-terminated UTF-16 string that outlives the
    // call; the search is limited to System32.
    let module = unsafe {
        LoadLibraryExW(
            dll.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return None;
    }
    // SAFETY: `module` is a loaded library (never freed, so the function
    // stays valid) and the name is NUL-terminated.
    let proc = unsafe { GetProcAddress(module, c"ucal_getDefaultTimeZone".as_ptr().cast()) }?;
    // SAFETY: ICU declares `int32_t ucal_getDefaultTimeZone(UChar *result,
    // int32_t capacity, UErrorCode *status)`, which is this type.
    let get: GetDefaultTimeZone = unsafe { std::mem::transmute(proc) };
    let mut buf = [0u16; 128];
    let mut status = 0i32;
    // SAFETY: ICU writes at most `capacity` units into `buf` and sets
    // `status`; both live on this frame.
    let len = unsafe { get(buf.as_mut_ptr(), buf.len() as i32, &mut status) };
    // ICU error codes are positive; zero and negative (warnings) are fine.
    if status > 0 || len <= 0 {
        return None;
    }
    String::from_utf16(&buf[..(len as usize).min(buf.len())]).ok()
}

#[cfg(not(any(unix, windows)))]
fn system_zone() -> Option<String> {
    None
}

/// Windows' own name for the time zone (`GMT Standard Time`), for
/// systems without ICU.
#[cfg(windows)]
fn windows_zone_name() -> Option<String> {
    use windows_sys::Win32::System::Time::GetDynamicTimeZoneInformation;
    // SAFETY: the call only writes the struct it is given, which lives on
    // this stack frame.
    let info = unsafe {
        let mut info = std::mem::zeroed();
        GetDynamicTimeZoneInformation(&mut info);
        info
    };
    let key = &info.TimeZoneKeyName;
    let len = key.iter().position(|&c| c == 0).unwrap_or(key.len());
    String::from_utf16(&key[..len])
        .ok()
        .filter(|k| !k.is_empty())
}

#[cfg(not(windows))]
fn windows_zone_name() -> Option<String> {
    None
}

/// The local UTC offset in hours, east positive.
#[cfg(unix)]
fn utc_offset_hours() -> f64 {
    // SAFETY: `time` accepts a null pointer; `localtime_r` writes only the
    // `tm` it is given, which lives on this stack frame.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 0.0;
        }
        tm.tm_gmtoff as f64 / 3600.0
    }
}

/// The local UTC offset in hours, east positive.
#[cfg(windows)]
fn utc_offset_hours() -> f64 {
    use windows_sys::Win32::System::Time::GetTimeZoneInformation;
    // What `GetTimeZoneInformation` returns (winnt.h).
    const TIME_ZONE_ID_STANDARD: u32 = 1;
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
    // SAFETY: `GetTimeZoneInformation` only writes the struct it is given,
    // which lives on this stack frame.
    let (id, info) = unsafe {
        let mut info = std::mem::zeroed();
        (GetTimeZoneInformation(&mut info), info)
    };
    let bias = info.Bias
        + match id {
            TIME_ZONE_ID_DAYLIGHT => info.DaylightBias,
            TIME_ZONE_ID_STANDARD => info.StandardBias,
            _ => 0,
        };
    -f64::from(bias) / 60.0
}

#[cfg(not(any(unix, windows)))]
fn utc_offset_hours() -> f64 {
    0.0
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn this_windows_zone_name_has_a_city_unless_generic() {
        let name = super::windows_zone_name().expect("a time zone key name");
        // "UTC", "UTC+12", "Dateline Standard Time" and the like (build
        // machines run on UTC) have no city and get the equator day.
        let generic = name.starts_with("UTC") || name == "Dateline Standard Time";
        assert!(
            generic || drivey_core::sun::windows_zone_place(&name).is_some(),
            "{name}"
        );
    }
}
