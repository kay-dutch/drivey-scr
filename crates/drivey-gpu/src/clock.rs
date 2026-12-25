//! The local time of day, for the time-of-day look.

use std::sync::OnceLock;

/// Hours since local midnight, 0 to 24.  `DRIVEY_HOUR` (e.g. `21.5`)
/// fixes it, for renders of a given hour.
pub fn local_hour() -> f32 {
    static FIXED: OnceLock<Option<f32>> = OnceLock::new();
    let fixed = FIXED.get_or_init(|| {
        std::env::var("DRIVEY_HOUR")
            .ok()
            .and_then(|h| h.trim().parse::<f32>().ok())
            .map(|h| h.rem_euclid(24.0))
    });
    fixed.unwrap_or_else(system_hour)
}

#[cfg(unix)]
fn system_hour() -> f32 {
    // SAFETY: `time` accepts a null pointer; `localtime_r` writes only the
    // `tm` it is given, which lives on this stack frame.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 12.0;
        }
        tm.tm_hour as f32 + tm.tm_min as f32 / 60.0 + tm.tm_sec as f32 / 3600.0
    }
}

#[cfg(windows)]
fn system_hour() -> f32 {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: `GetLocalTime` only writes the `SYSTEMTIME` it is given,
    // which lives on this stack frame.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    f32::from(t.wHour) + f32::from(t.wMinute) / 60.0 + f32::from(t.wSecond) / 3600.0
}

#[cfg(not(any(unix, windows)))]
fn system_hour() -> f32 {
    12.0
}
