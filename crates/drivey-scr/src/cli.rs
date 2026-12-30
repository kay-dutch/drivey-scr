//! Command line, including the Windows screensaver conventions.

use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use drivey_core::camera::Mount;
use drivey_core::car::DrivingSide;
use drivey_core::settings::{Look, Settings, TimeOfDay};

/// Which camera mount to render from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CameraArg {
    /// In the driver's seat.
    Driver,
    /// On the hood.
    Hood,
    /// Behind the car.
    Chase,
}

impl From<CameraArg> for Mount {
    fn from(c: CameraArg) -> Mount {
        match c {
            CameraArg::Driver => Mount::Driver,
            CameraArg::Hood => Mount::Hood,
            CameraArg::Chase => Mount::Chase,
        }
    }
}

/// How the drive is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LookArg {
    /// The duotone silhouettes.
    Normal,
    /// Pale outlines on Prussian blue.
    Blueprint,
    /// A green vector display.
    Retro,
    /// The colours slowly cycling.
    Technicolor,
    /// Bold colours following the real sun (`time-of-day` before 0.3.8).
    #[value(alias = "time-of-day")]
    Cartoon,
}

/// The time of day the drive is set at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TimeArg {
    /// The real time of day.
    Clock,
    /// The original's dusk, each level's classic colours.
    #[value(alias = "original")]
    Classic,
    /// Just before sunrise.
    Dawn,
    /// The sun at its highest.
    Midday,
    /// The sun low in the west.
    Sunset,
    /// The sun just under the horizon.
    Dusk,
    /// The sun at its lowest.
    Night,
}

impl From<TimeArg> for TimeOfDay {
    fn from(t: TimeArg) -> TimeOfDay {
        match t {
            TimeArg::Clock => TimeOfDay::Clock,
            TimeArg::Classic => TimeOfDay::Classic,
            TimeArg::Dawn => TimeOfDay::Dawn,
            TimeArg::Midday => TimeOfDay::Midday,
            TimeArg::Sunset => TimeOfDay::Sunset,
            TimeArg::Dusk => TimeOfDay::Dusk,
            TimeArg::Night => TimeOfDay::Night,
        }
    }
}

impl From<LookArg> for Look {
    fn from(l: LookArg) -> Look {
        match l {
            LookArg::Normal => Look::Normal,
            LookArg::Blueprint => Look::Blueprint,
            LookArg::Retro => Look::Retro,
            LookArg::Technicolor => Look::Technicolor,
            LookArg::Cartoon => Look::Cartoon,
        }
    }
}

/// Which side of the road.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SideArg {
    /// Keep right (the original's default).
    Right,
    /// Keep left.
    Left,
}

impl From<SideArg> for DrivingSide {
    fn from(s: SideArg) -> DrivingSide {
        match s {
            SideArg::Right => DrivingSide::Right,
            SideArg::Left => DrivingSide::Left,
        }
    }
}

/// How the program was asked to run.
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    /// Full screen on every monitor, exit on any input.
    Saver,
    /// `n` small windows, one simulated monitor each, for development.
    Test(usize),
    /// One resizable window.
    Window,
    /// Render one frame to a PNG without opening a window.
    Dump {
        /// Output file.
        path: PathBuf,
    },
    /// Windows screensaver preview inside the control panel's window.
    Preview(isize),
    /// The settings dialog on Windows (over the control panel's window
    /// when the host passed one); elsewhere, print the settings.
    Configure {
        /// The window handle from `/c:hwnd`.
        parent: Option<isize>,
    },
}

/// Drivey: the 2005 twilight driving demo as a screensaver.
#[derive(Debug, Parser)]
#[command(name = "drivey-scr", version, about, long_about = None)]
pub struct Cli {
    /// Run full screen on every monitor and exit on any key or mouse
    /// movement (this is what a screensaver host does; also the default).
    #[arg(short = 's', long)]
    pub saver: bool,

    /// Open N small windows, one per simulated monitor, to try the
    /// multi-monitor behaviour on a single screen.
    #[arg(short = 't', long, value_name = "N")]
    pub test: Option<usize>,

    /// Open one resizable window.
    #[arg(short = 'w', long)]
    pub window: bool,

    /// Render one frame to this PNG file instead of opening a window.
    #[arg(long, value_name = "FILE")]
    pub dump: Option<PathBuf>,

    /// Show the settings file and its contents.
    #[arg(long)]
    pub configure: bool,

    /// Save the settings given on this command line (level, minutes,
    /// side, camera) so every later run uses them, and exit.
    #[arg(long)]
    pub save: bool,

    /// Level: a built-in name (IndustrialZone, DeepDarkNight, Tunnel,
    /// City, WarpGate, Spectre, CliffsideBeach, TrainTracks, Overpass), a
    /// path to a level file, or `random` to rotate through all of them
    /// (saved setting; default IndustrialZone).
    #[arg(long)]
    pub level: Option<String>,

    /// Minutes each level stays on when rotating; 0 never switches (saved
    /// setting).
    #[arg(long, value_name = "MINUTES")]
    pub minutes: Option<f32>,

    /// Which side of the road to drive on (saved setting).
    #[arg(long, value_enum)]
    pub side: Option<SideArg>,

    /// Camera mount on the middle screen; the screens left and right of
    /// it continue the view sideways (saved setting).
    #[arg(long, value_enum)]
    pub camera: Option<CameraArg>,

    /// Cruise speed in mph on the usual levels (saved setting, default 70).
    #[arg(long, value_name = "MPH")]
    pub speed: Option<f32>,

    /// Other cars on the road (saved setting, default 8).
    #[arg(long, value_name = "N")]
    pub cars: Option<u32>,

    /// Show the dashboard in the driver's view, `true` or `false` (saved
    /// setting, default false).
    #[arg(long, value_name = "BOOL")]
    pub dashboard: Option<bool>,

    /// How the drive is drawn (saved setting, default cartoon).
    #[arg(long, value_enum)]
    pub look: Option<LookArg>,

    /// The time of day the drive is set at (saved setting, default clock).
    #[arg(long, value_enum)]
    pub time: Option<TimeArg>,

    /// Rain, snow and storms now and then, `true` or `false` (saved
    /// setting, default true).
    #[arg(long, value_name = "BOOL")]
    pub weather: Option<bool>,

    /// Frames per second to aim for, 0 = every vsync (saved setting,
    /// default 30).
    #[arg(long, value_name = "FPS")]
    pub fps: Option<u32>,

    /// Which screens run it, left to right, e.g. `on,off,on` (saved
    /// setting; screens past the end of the list are on, and at least one
    /// is always on).
    #[arg(long, value_name = "on,off,...", value_delimiter = ',', value_parser = parse_switch)]
    pub monitors: Option<Vec<bool>>,

    /// Read level files from this directory instead of the built-in
    /// copies (for editing levels).
    #[arg(long, value_name = "DIR")]
    pub levels_dir: Option<PathBuf>,

    /// Window or dump size, WIDTHxHEIGHT.
    #[arg(long, default_value = "1280x720", value_parser = parse_size)]
    pub size: (u32, u32),

    /// With --dump: three screens instead of one, left, middle and right,
    /// each WIDTHxHEIGHT (e.g. 640x360,1280x360,640x360), rendered as a
    /// panorama shows them and put side by side in one picture.
    #[arg(long, value_delimiter = ',', value_parser = parse_size)]
    pub dump_screens: Option<Vec<(u32, u32)>>,

    /// Random seed for roads, cityscapes, clouds and the level order
    /// (default: from the clock).
    #[arg(long)]
    pub seed: Option<u64>,

    /// With --dump: seconds of driving to simulate before the frame.
    #[arg(long, default_value_t = 0.0, value_name = "SECS")]
    pub seconds: f64,

    /// Quit after this many seconds (any windowed mode).
    #[arg(long, value_name = "SECS")]
    pub exit_after: Option<f64>,

    /// In window or test mode, save what each window shows after this
    /// many seconds to drivey-<n>.png in the current directory (pressing
    /// `s` does the same at any time).
    #[arg(long, value_name = "SECS")]
    pub snapshot_after: Option<f64>,
}

fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("expected WIDTHxHEIGHT, got {s}"))?;
    let w: u32 = w.trim().parse().map_err(|e| format!("bad width: {e}"))?;
    let h: u32 = h.trim().parse().map_err(|e| format!("bad height: {e}"))?;
    if w == 0 || h == 0 {
        return Err("size must be positive".into());
    }
    if w > 16_384 || h > 16_384 {
        return Err("size must be at most 16384x16384".into());
    }
    Ok((w, h))
}

/// Clamp a seconds value from the command line to something `Duration`
/// accepts: finite, at least 0, at most a day.
fn secs(v: f64) -> Option<Duration> {
    v.is_finite()
        .then(|| Duration::from_secs_f64(v.clamp(0.0, 86_400.0)))
}

/// `on`/`off` (also `true`/`false`, `1`/`0`, `yes`/`no`).
fn parse_switch(s: &str) -> Result<bool, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        other => Err(format!("expected on or off, got {other:?}")),
    }
}

/// Windows passes `/s`, `/c[:hwnd]` or `/p hwnd` (also `/p:hwnd`) to a
/// `.scr`.  Returns the mode if the arguments follow that convention.
pub fn windows_saver_args(args: &[String]) -> Option<Mode> {
    let first = args.first()?;
    if !first.starts_with('/') || first.len() < 2 {
        return None;
    }
    let body = &first[1..];
    let (flag, inline) = match body.split_once(':') {
        Some((f, v)) => (f, Some(v)),
        None => (body, None),
    };
    let value = inline.map(str::to_string).or_else(|| args.get(1).cloned());
    let parse_hwnd = |v: Option<String>| {
        v.and_then(|v| v.trim().parse::<isize>().ok())
            .filter(|h| *h != 0)
    };
    match flag.to_ascii_lowercase().as_str() {
        "s" => Some(Mode::Saver),
        "p" | "l" => parse_hwnd(value).map(Mode::Preview),
        "c" | "a" => Some(Mode::Configure {
            parent: parse_hwnd(inline.map(str::to_string)),
        }),
        _ => None,
    }
}

impl Cli {
    /// The saved settings with this command line's overrides applied.
    pub fn settings(&self, saved: Settings) -> Settings {
        let mut s = saved;
        if let Some(level) = &self.level {
            s.level = level.clone();
        }
        if let Some(m) = self.minutes {
            s.minutes = m;
        }
        if let Some(side) = self.side {
            s.side = side.into();
        }
        if let Some(camera) = self.camera {
            s.camera = camera.into();
        }
        if let Some(speed) = self.speed {
            s.speed = speed;
        }
        if let Some(cars) = self.cars {
            s.cars = cars;
        }
        if let Some(dashboard) = self.dashboard {
            s.dashboard = dashboard;
        }
        if let Some(weather) = self.weather {
            s.weather = weather;
        }
        if let Some(look) = self.look {
            s.look = look.into();
        }
        if let Some(time) = self.time {
            s.time = time.into();
        }
        if let Some(fps) = self.fps {
            s.fps = fps;
        }
        if let Some(monitors) = &self.monitors {
            s.monitors = monitors.clone();
        }
        s.normalized()
    }

    /// The mode the arguments ask for.
    pub fn mode(&self) -> Mode {
        if self.configure {
            return Mode::Configure { parent: None };
        }
        if let Some(path) = &self.dump {
            return Mode::Dump { path: path.clone() };
        }
        if let Some(n) = self.test {
            return Mode::Test(n.max(1));
        }
        if self.window {
            return Mode::Window;
        }
        Mode::Saver
    }

    /// How long to run, if limited.
    pub fn exit_after(&self) -> Option<Duration> {
        self.exit_after.and_then(secs)
    }

    /// When to take the snapshot, if asked.
    pub fn snapshot_after(&self) -> Option<Duration> {
        self.snapshot_after.and_then(secs)
    }

    /// The seed, from the clock when not given.
    pub fn seed(&self) -> u64 {
        self.seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_millis() as u64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn windows_conventions() {
        assert_eq!(windows_saver_args(&args(&["/s"])), Some(Mode::Saver));
        assert_eq!(windows_saver_args(&args(&["/S"])), Some(Mode::Saver));
        assert_eq!(
            windows_saver_args(&args(&["/c"])),
            Some(Mode::Configure { parent: None })
        );
        assert_eq!(
            windows_saver_args(&args(&["/c:1234"])),
            Some(Mode::Configure { parent: Some(1234) })
        );
        assert_eq!(
            windows_saver_args(&args(&["/c:0"])),
            Some(Mode::Configure { parent: None })
        );
        assert_eq!(
            windows_saver_args(&args(&["/p", "4242"])),
            Some(Mode::Preview(4242))
        );
        assert_eq!(
            windows_saver_args(&args(&["/p:4242"])),
            Some(Mode::Preview(4242))
        );
        assert_eq!(windows_saver_args(&args(&["--test", "2"])), None);
        assert_eq!(windows_saver_args(&args(&["-s", "--seed", "1"])), None);
        assert_eq!(windows_saver_args(&args(&[])), None);
    }

    #[test]
    fn modes_sizes_and_times() {
        let cli = Cli::parse_from(["drivey-scr", "--dump", "x.png", "--size", "320x240"]);
        assert_eq!(
            cli.mode(),
            Mode::Dump {
                path: "x.png".into()
            }
        );
        assert_eq!(cli.size, (320, 240));
        assert!(parse_size("640").is_err());
        assert!(parse_size("0x1").is_err());
        assert_eq!(Cli::parse_from(["drivey-scr"]).mode(), Mode::Saver);
        assert_eq!(
            Cli::parse_from(["drivey-scr", "--test", "0"]).mode(),
            Mode::Test(1)
        );
        assert_eq!(Cli::parse_from(["drivey-scr", "-w"]).mode(), Mode::Window);
        assert_eq!(
            Cli::parse_from(["drivey-scr", "--configure"]).mode(),
            Mode::Configure { parent: None }
        );
        let cli = Cli::parse_from(["drivey-scr", "--exit-after", "2.5", "--seed", "4"]);
        assert_eq!(cli.exit_after(), Some(Duration::from_millis(2500)));
        assert_eq!(cli.snapshot_after(), None);
        assert_eq!(cli.seed(), 4);
        for word in ["classic", "original"] {
            let cli = Cli::parse_from(["drivey-scr", "--time", word]);
            assert_eq!(cli.time.map(TimeOfDay::from), Some(TimeOfDay::Classic));
        }
    }

    #[test]
    fn settings_overrides() {
        let cli = Cli::parse_from([
            "drivey-scr",
            "--level",
            "Tunnel",
            "--side",
            "left",
            "--camera",
            "chase",
            "--minutes",
            "0",
            "--speed",
            "65",
            "--cars",
            "16",
            "--dashboard",
            "false",
            "--look",
            "blueprint",
            "--weather",
            "false",
        ]);
        let s = cli.settings(Settings::default());
        assert_eq!(s.level, "Tunnel");
        assert_eq!(s.side, DrivingSide::Left);
        assert_eq!(s.camera, Mount::Chase);
        assert_eq!(s.minutes, 0.0);
        assert_eq!(s.speed, 65.0);
        assert_eq!(s.cars, 16);
        assert!(!s.dashboard);
        assert_eq!(s.look, Look::Blueprint);
        assert!(!s.weather);
        let cli = Cli::parse_from(["drivey-scr", "--monitors", "off,off"]);
        assert_eq!(
            cli.settings(Settings::default()).monitors,
            vec![true, false]
        );
        assert!(Cli::try_parse_from(["drivey-scr", "--monitors", "maybe"]).is_err());
        let cli = Cli::parse_from(["drivey-scr", "--level", "rotate"]);
        assert!(cli.settings(s).is_random());
        assert_eq!(
            Cli::parse_from(["drivey-scr"])
                .settings(Settings::default())
                .level,
            "IndustrialZone"
        );
    }
}
