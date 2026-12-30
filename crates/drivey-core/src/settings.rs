//! User settings, kept between runs in a small TOML file (the NoSignal
//! pattern: every field has a default, unknown keys are ignored, `version`
//! records the layout for migrations later).

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::camera::Mount;
use crate::car::DrivingSide;

/// Minutes per level the dialog offers.
pub const MINUTES_CHOICES: [f32; 4] = [1.0, 3.0, 10.0, 0.0];

/// Numbers of other cars the dialog offers.
pub const CARS_CHOICES: [u32; 4] = [0, 8, 16, 24];

/// Speeds the dialog offers, mph.
pub const SPEED_CHOICES: [f32; 5] = [55.0, 65.0, 70.0, 75.0, 85.0];

/// Metres per second in one mile per hour.
pub const MPH: f64 = 0.447_04;

/// The cruise speed the levels assume (50/3 m/s); a level's own
/// `cruise-speed` scales the chosen speed relative to this.
pub const LEVEL_CRUISE: f64 = 50.0 / 3.0;

/// The `level` value that means "rotate through all levels".
pub const RANDOM: &str = "random";

/// The level shown by default, and in the preview when the choice is
/// random.
pub const DEFAULT_LEVEL: &str = "IndustrialZone";

/// How the drive is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    /// The duotone silhouettes.
    #[default]
    Normal,
    /// Pale outlines of every piece on Prussian blue, no sky (Drivey.js's
    /// wireframe effect).
    Blueprint,
    /// A green vector display: every edge and crease in glowing lines,
    /// hidden lines removed, the other cars in red.
    Retro,
    /// The duotone silhouettes with the tint's hue slowly turning through
    /// every colour (Drivey.js's technicolor effect).
    Technicolor,
    /// The duotone silhouettes in bold colours following the real sun:
    /// dark violet at night, purple and red at dawn, blue with painted
    /// road lines by day, gold and deep red at sunset.  Saved files from
    /// before it was renamed say `time-of-day`.
    #[serde(alias = "time-of-day")]
    Cartoon,
}

/// The looks in dialog order.
pub const LOOKS: [Look; 5] = [
    Look::Normal,
    Look::Cartoon,
    Look::Blueprint,
    Look::Retro,
    Look::Technicolor,
];

/// What the dialogs call the looks, in [`LOOKS`] order.
pub const LOOK_NAMES: [&str; 5] = [
    "Normal",
    "Cartoon",
    "Blueprint",
    "Retro wireframe",
    "Technicolor",
];

/// The time of day the drive is set at: the real one, or a moment of
/// today held all the time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TimeOfDay {
    /// The real time of day, the sun where it stands now.
    #[default]
    Clock,
    /// The original's: dusk with the lights on, in each level's classic
    /// colours, whatever the look (`"original"` in older settings files).
    #[serde(alias = "original")]
    Classic,
    /// Just before sunrise.
    Dawn,
    /// The sun at its highest.
    Midday,
    /// The sun low in the west.
    Sunset,
    /// The sun just under the horizon, the lights coming on.
    Dusk,
    /// The sun at its lowest.
    Night,
}

/// The times of day in dialog order.
pub const TIMES: [TimeOfDay; 7] = [
    TimeOfDay::Clock,
    TimeOfDay::Classic,
    TimeOfDay::Dawn,
    TimeOfDay::Midday,
    TimeOfDay::Sunset,
    TimeOfDay::Dusk,
    TimeOfDay::Night,
];

/// What the dialogs call the times of day, in [`TIMES`] order.
pub const TIME_NAMES: [&str; 7] = [
    "Follow the real time",
    "Classic",
    "Dawn",
    "Midday",
    "Sunset",
    "Dusk",
    "Night",
];

/// Which of the `connected` screens (left to right) run the saver: their
/// switches (a screen past the end of `switches` is on), and when none of
/// them is on, the first.  Ticked screens need not be connected now ("2
/// and 3" on a laptop alone): something must still show.  Every caller
/// takes its roles and its windows from this one list.
pub fn screens_on(switches: &[bool], connected: usize) -> Vec<bool> {
    let mut on: Vec<bool> = (0..connected)
        .map(|i| switches.get(i).copied().unwrap_or(true))
        .collect();
    if !on.iter().any(|&o| o)
        && let Some(first) = on.first_mut()
    {
        *first = true;
    }
    on
}

/// The switches after a dialog's Save: the first `boxes.len()` (the screens
/// connected now, which have boxes) as ticked, the rest (screens not
/// connected now) kept, so "2 and 3" chosen at a desk survives a Save made
/// on the laptop alone.
pub fn with_boxes(switches: &[bool], boxes: &[bool]) -> Vec<bool> {
    let mut out = boxes.to_vec();
    out.extend(switches.iter().skip(boxes.len()));
    out
}

/// Everything the settings dialog edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Layout version of the file.
    pub version: u32,
    /// The level to show: a built-in name or a file path, or [`RANDOM`]
    /// to rotate through the built-in levels.
    pub level: String,
    /// Minutes each level stays on when rotating; 0 = never switch.
    pub minutes: f32,
    /// Which side of the road the car keeps to.
    pub side: DrivingSide,
    /// Camera mount on the middle screen (its neighbours continue the
    /// view sideways); not in the dialogs, only in the file.
    pub camera: Mount,
    /// The time of day the drive is set at.
    pub time: TimeOfDay,
    /// Cruise speed, mph, on the usual levels.
    pub speed: f32,
    /// Other cars on the road.
    pub cars: u32,
    /// The dashboard in the driver's view (off by default).
    pub dashboard: bool,
    /// How the drive is drawn.
    pub look: Look,
    /// Rain, snow and storms now and then (silhouette looks).
    pub weather: bool,
    /// Frames per second to aim for (0 = every vsync). 30 keeps the CPU
    /// cost of presenting down; the macOS bundle runs at 30 anyway.
    pub fps: u32,
    /// Which screens run it, counted left to right (then top to bottom)
    /// as the desktop lays them out; screens past the end of the list
    /// are on, and an empty list is every screen.  The rest stay black.
    /// At least one is on: all off is repaired to the first on.
    pub monitors: Vec<bool>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: 1,
            level: DEFAULT_LEVEL.to_string(),
            minutes: 3.0,
            side: DrivingSide::Right,
            camera: Mount::Driver,
            time: TimeOfDay::Clock,
            speed: 70.0,
            cars: 8,
            dashboard: false,
            look: Look::Cartoon,
            weather: true,
            fps: 30,
            monitors: Vec::new(),
        }
    }
}

/// Why settings could not be saved.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SettingsError {
    /// No settings directory could be determined on this system.
    #[error("no settings directory on this system")]
    NoDirectory,
    /// The file or its directory could not be written.
    #[error("could not write {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
    /// The settings could not be encoded.
    #[error("could not encode settings: {0}")]
    Encode(#[from] toml::ser::Error),
}

impl Settings {
    /// Where the settings live: `~/Library/Application Support/Drivey` on
    /// macOS, `%APPDATA%\Drivey` on Windows, `$XDG_CONFIG_HOME/drivey` (or
    /// `~/.config/drivey`) elsewhere.
    pub fn path() -> Option<PathBuf> {
        let dir = if cfg!(target_os = "macos") {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join("Library/Application Support/Drivey"))
        } else if cfg!(windows) {
            std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Drivey"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
                .map(|c| c.join("drivey"))
        }?;
        Some(dir.join("settings.toml"))
    }

    /// Load the saved settings, or the defaults when there is no file.  A
    /// file that cannot be read or parsed is logged and treated as absent.
    pub fn load() -> Self {
        match Self::path() {
            Some(path) => Self::load_from(&path),
            None => Self::default(),
        }
    }

    /// Load from a specific file (see [`Settings::load`]).
    pub fn load_from(path: &std::path::Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).unwrap_or_else(|e| {
                tracing::warn!(path = %path.display(), error = %e, "settings file is not valid; using defaults");
                Self::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "could not read settings; using defaults");
                Self::default()
            }
        }
    }

    /// Parse the TOML text of a settings file.  The result is normalised
    /// (see [`Settings::normalized`]).
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str::<Self>(text).map(Self::normalized)
    }

    /// A copy with impossible choices repaired: a finite non-negative
    /// rotation period, no empty level name.
    pub fn normalized(mut self) -> Self {
        if !self.minutes.is_finite() || self.minutes < 0.0 {
            self.minutes = Self::default().minutes;
        }
        if !self.speed.is_finite() || self.speed <= 0.0 {
            self.speed = Self::default().speed;
        }
        self.cars = self.cars.min(64);
        self.fps = self.fps.min(240);
        if !self.monitors.is_empty() && !self.monitors.iter().any(|&on| on) {
            // Every screen off would be no screen saver at all.
            self.monitors[0] = true;
        }
        let level = self.level.trim();
        self.level = if level.is_empty() {
            DEFAULT_LEVEL.to_string()
        } else if level.eq_ignore_ascii_case(RANDOM) || level.eq_ignore_ascii_case("rotate") {
            RANDOM.to_string()
        } else {
            level.to_string()
        };
        self
    }

    /// Whether screen `index` (left to right) runs it.
    pub fn monitor_on(&self, index: usize) -> bool {
        self.monitors.get(index).copied().unwrap_or(true)
    }

    /// Which of the `connected` screens run it (see [`screens_on`]).
    pub fn screens_on(&self, connected: usize) -> Vec<bool> {
        screens_on(&self.monitors, connected)
    }

    /// Whether levels rotate at random.
    pub fn is_random(&self) -> bool {
        self.level == RANDOM
    }

    /// The levels to show: all built-in ones when random, else the one.
    pub fn level_names(&self) -> Vec<String> {
        if self.is_random() {
            crate::levels::rotation_names()
                .iter()
                .map(|s| s.to_string())
                .collect()
        } else {
            vec![self.level.clone()]
        }
    }

    /// The rotation period; `None` when levels never switch.
    pub fn period(&self) -> Option<Duration> {
        (self.minutes.is_finite() && self.minutes > 0.0)
            .then(|| Duration::from_secs_f32(self.minutes.clamp(0.1, 24.0 * 60.0) * 60.0))
    }

    /// Position of the current period in [`MINUTES_CHOICES`] (the closest).
    pub fn minutes_index(&self) -> usize {
        MINUTES_CHOICES
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (**a - self.minutes)
                    .abs()
                    .total_cmp(&(**b - self.minutes).abs())
            })
            .map_or(0, |(i, _)| i)
    }

    /// Set the period to the choice at `index` in [`MINUTES_CHOICES`].
    pub fn set_minutes_index(&mut self, index: usize) {
        self.minutes = MINUTES_CHOICES.get(index).copied().unwrap_or(3.0);
    }

    /// The speed to hold on a level whose file asks for `level_cruise`
    /// m/s, in m/s: the chosen mph, scaled by how the level's cruise speed
    /// compares with the usual one.
    pub fn target_speed(&self, level_cruise: f64) -> f64 {
        let scale = if level_cruise > 0.0 {
            level_cruise / LEVEL_CRUISE
        } else {
            1.0
        };
        f64::from(self.speed.clamp(1.0, 300.0)) * MPH * scale
    }

    /// Position of the current speed in [`SPEED_CHOICES`] (the closest).
    pub fn speed_index(&self) -> usize {
        SPEED_CHOICES
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (**a - self.speed)
                    .abs()
                    .total_cmp(&(**b - self.speed).abs())
            })
            .map_or(2, |(i, _)| i)
    }

    /// Set the speed to the choice at `index` in [`SPEED_CHOICES`].
    pub fn set_speed_index(&mut self, index: usize) {
        self.speed = SPEED_CHOICES.get(index).copied().unwrap_or(70.0);
    }

    /// Position of the number of cars in [`CARS_CHOICES`] (the closest).
    pub fn cars_index(&self) -> usize {
        CARS_CHOICES
            .iter()
            .enumerate()
            .min_by_key(|(_, c)| c.abs_diff(self.cars))
            .map_or(1, |(i, _)| i)
    }

    /// Set the number of cars to the choice at `index` in [`CARS_CHOICES`].
    pub fn set_cars_index(&mut self, index: usize) {
        self.cars = CARS_CHOICES.get(index).copied().unwrap_or(8);
    }

    /// Encode as TOML, with a comment explaining the keys (for editing
    /// the file by hand where there is no dialog).
    pub fn to_toml(&self) -> Result<String, toml::ser::Error> {
        let body = toml::to_string_pretty(self)?;
        Ok(format!(
            "# Drivey settings. Keys:\n\
             #   level     \"IndustrialZone\", \"DeepDarkNight\", \"Tunnel\", \"City\", \"StarGate\",\n\
             #             \"Spectre\", \"CliffsideBeach\", \"TrainTracks\", \"Overpass\",\n\
             #             a path to a level file, or \"random\" to rotate through them all\n\
             #   minutes   minutes per level when random (0 = never change)\n\
             #   side      \"right\" or \"left\"\n\
             #   camera    \"driver\", \"hood\" or \"chase\" (the middle screen)\n\
             #   speed     cruise speed in mph on the usual levels\n\
             #   cars      other cars on the road\n\
             #   dashboard true or false\n\
             #   look      \"cartoon\", \"normal\", \"blueprint\", \"retro\" or \"technicolor\"\n\
             #   time      \"clock\" (follow the real time), \"classic\", \"dawn\", \"midday\",\n\
             #             \"sunset\", \"dusk\" or \"night\"\n\
             #   weather   true or false: rain, snow and storms now and then\n\
             #   fps       frames per second (0 = every vsync)\n\
             #   monitors  [true, false, ...] per screen left to right (missing = on)\n\n{body}"
        ))
    }

    /// Write the settings file, creating its directory.  What is written is
    /// normalised (see [`Settings::normalized`]).
    pub fn save(&self) -> Result<(), SettingsError> {
        let path = Self::path().ok_or(SettingsError::NoDirectory)?;
        self.save_to(&path)
    }

    /// Write to a specific file (see [`Settings::save`]).
    pub fn save_to(&self, path: &std::path::Path) -> Result<(), SettingsError> {
        let io = |source| SettingsError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(path, self.clone().normalized().to_toml()?).map_err(io)?;
        tracing::info!(path = %path.display(), "settings saved");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_lenient_parsing() {
        let s = Settings {
            level: "Tunnel".into(),
            minutes: 10.0,
            side: DrivingSide::Left,
            camera: Mount::Chase,
            ..Settings::default()
        };
        let text = s.to_toml().unwrap();
        assert!(text.contains("side = \"left\""), "{text}");
        assert!(text.contains("camera = \"chase\""), "{text}");
        assert_eq!(Settings::parse(&text).unwrap(), s);
        let s = Settings::parse("camera = \"hood\"\nfuture_option = 3\n").unwrap();
        assert_eq!(s.camera, Mount::Hood);
        assert_eq!(s.time, TimeOfDay::Clock);
        // Classic was once called Original.
        let s = Settings::parse("time = \"original\"\n").unwrap();
        assert_eq!(s.time, TimeOfDay::Classic);
        assert!(s.to_toml().unwrap().contains("time = \"classic\""));
        for t in TIMES {
            let s = Settings {
                time: t,
                ..Settings::default()
            };
            assert_eq!(Settings::parse(&s.to_toml().unwrap()).unwrap(), s);
        }
        assert_eq!(
            Settings::parse("time = \"dusk\"").unwrap().time,
            TimeOfDay::Dusk
        );
        assert_eq!(s.level, DEFAULT_LEVEL);
        assert!(!s.is_random());
        assert_eq!(s.level_names(), vec![DEFAULT_LEVEL.to_string()]);
        let r = Settings::parse("level = \"Random\"").unwrap();
        assert!(r.is_random());
        assert_eq!(r.level_names().len(), 9);
        assert_eq!(Settings::parse(&r.to_toml().unwrap()).unwrap(), r);
        assert_eq!(Settings::parse("").unwrap(), Settings::default());
        assert!(Settings::parse("side = \"middle\"").is_err());
        assert_eq!(
            Settings::parse("look = \"blueprint\"").unwrap().look,
            Look::Blueprint
        );
        assert_eq!(
            Settings::parse("look = \"retro\"").unwrap().look,
            Look::Retro
        );
        assert_eq!(
            Settings::parse("look = \"technicolor\"").unwrap().look,
            Look::Technicolor
        );
        assert_eq!(
            Settings::parse("look = \"cartoon\"").unwrap().look,
            Look::Cartoon
        );
        // Its name before 0.3.8.
        assert_eq!(
            Settings::parse("look = \"time-of-day\"").unwrap().look,
            Look::Cartoon
        );
    }

    #[test]
    fn screens_tick_freely_and_something_always_shows() {
        // The on-list for "2 and 3" with 1, 3, 4 and no screens connected.
        let ticked = [false, true, true];
        assert_eq!(screens_on(&ticked, 1), vec![true]);
        assert_eq!(screens_on(&ticked, 3), vec![false, true, true]);
        assert_eq!(screens_on(&ticked, 4), vec![false, true, true, true]);
        assert!(screens_on(&ticked, 0).is_empty());
        assert_eq!(screens_on(&[], 2), vec![true, true]);
        // A Save on the laptop alone keeps the desk's choice for screens 2
        // and 3, and the laptop still shows the drive.
        let saved = with_boxes(&ticked, &[false]);
        assert_eq!(saved, vec![false, true, true]);
        assert_eq!(screens_on(&saved, 1), vec![true]);
        assert_eq!(screens_on(&saved, 3), vec![false, true, true]);
        assert_eq!(
            with_boxes(&ticked, &[true, false, true, false]),
            vec![true, false, true, false]
        );
        assert_eq!(with_boxes(&[], &[false, true]), vec![false, true]);
        // All off saves the first on; "2 only" stays "2 only" through a save
        // and a load.
        let dir = std::env::temp_dir().join(format!("drivey-screens-test-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let all_off = Settings {
            monitors: vec![false, false],
            ..Settings::default()
        };
        all_off.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).monitors, vec![true, false]);
        let second_only = Settings {
            monitors: vec![false, true],
            ..Settings::default()
        };
        second_only.save_to(&path).unwrap();
        let back = Settings::load_from(&path);
        assert_eq!(back.monitors, vec![false, true]);
        assert_eq!(back.screens_on(2), vec![false, true]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn normalisation_and_periods() {
        // Every screen off is repaired to the first one on.
        let s = Settings::parse(
            "monitors = [false, false, false, false]\nminutes = -1\nlevel = \"  \"",
        )
        .unwrap();
        assert_eq!(s.minutes, 3.0);
        assert_eq!(s.level, DEFAULT_LEVEL);
        assert_eq!(s.monitors, vec![true, false, false, false]);
        assert!(s.monitor_on(0) && !s.monitor_on(1) && s.monitor_on(9));
        let s = Settings::parse("monitors = [true, false]").unwrap();
        assert_eq!(s.monitors, vec![true, false]);
        assert!(Settings::default().monitors.is_empty());
        assert_eq!(Settings::parse("level = \"rotate\"").unwrap().level, RANDOM);
        let mut s = Settings::default();
        assert_eq!(s.period(), Some(Duration::from_secs(180)));
        s.set_minutes_index(3);
        assert_eq!(s.period(), None);
        assert_eq!(s.minutes_index(), 3);
        s.minutes = 2.4;
        assert_eq!(s.minutes_index(), 1);
        // 70 mph on a usual level; the Cyber Tube asks for three times the
        // cruise speed, Overpass for 60 % of it.
        assert!((s.target_speed(LEVEL_CRUISE) - 31.29).abs() < 0.01);
        assert!((s.target_speed(50.0) - 93.88).abs() < 0.01);
        assert!((s.target_speed(10.0) - 18.78).abs() < 0.01);
        assert_eq!(s.speed_index(), 2);
        s.set_speed_index(4);
        assert_eq!(s.speed, 85.0);
        assert_eq!(Settings::parse("speed = -3").unwrap().speed, 70.0);
        assert_eq!(Settings::parse("cars = 999").unwrap().cars, 64);
        s.cars = 20;
        assert_eq!(s.cars_index(), 2);
        s.set_cars_index(3);
        assert_eq!(s.cars, 24);
    }

    #[test]
    fn every_default_is_a_decision_and_files_round_trip() {
        // Changing a default is a no-op for anyone with a saved file; this
        // test is here to make that choice deliberate.
        let d = Settings::default();
        assert_eq!(d.version, 1);
        assert_eq!(d.level, "IndustrialZone");
        assert_eq!(d.minutes, 3.0);
        assert_eq!(d.side, DrivingSide::Right);
        assert_eq!(d.camera, Mount::Driver);
        assert_eq!(d.time, TimeOfDay::Clock);
        assert_eq!(d.speed, 70.0);
        assert_eq!(d.cars, 8);
        assert!(!d.dashboard);
        assert_eq!(d.look, Look::Cartoon);
        assert!(d.weather);
        assert_eq!(d.fps, 30);
        assert!(d.monitors.is_empty());
        let dir = std::env::temp_dir().join(format!("drivey-settings-test-{}", std::process::id()));
        let path = dir.join("settings.toml");
        for (i, camera) in [Mount::Driver, Mount::Hood, Mount::Chase]
            .into_iter()
            .enumerate()
        {
            for side in [DrivingSide::Right, DrivingSide::Left] {
                for (k, minutes) in MINUTES_CHOICES.into_iter().enumerate() {
                    let s = Settings {
                        level: if i == 1 {
                            "Tunnel".into()
                        } else {
                            RANDOM.into()
                        },
                        minutes,
                        side,
                        camera,
                        ..Settings::default()
                    };
                    s.save_to(&path).unwrap();
                    let back = Settings::load_from(&path);
                    assert_eq!(back, s);
                    assert_eq!(back.minutes_index(), k);
                }
            }
        }
        assert_eq!(
            Settings::load_from(&dir.join("missing.toml")),
            Settings::default()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
