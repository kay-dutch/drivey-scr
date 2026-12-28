//! The original level files, built into the binary so the screensaver
//! needs no files beside it.

use crate::level::{Level, LevelError};

/// A built-in level: its file name (without `.html`) and its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    /// File name without extension, e.g. `IndustrialZone`.
    pub name: &'static str,
    /// The level file.
    pub text: &'static str,
    /// Whether the level rotation includes it (the dev levels are left
    /// out).
    pub rotates: bool,
}

macro_rules! builtin {
    ($name:literal, $rotates:expr) => {
        Builtin {
            name: $name,
            text: include_str!(concat!("../../../levels/", $name, ".html")),
            rotates: $rotates,
        }
    };
}

/// Every level that ships, in the dialogs' order: the Industrial Zone
/// first (the default and the showcase), then the other rotating levels
/// from the richest scene to the barest, then the ones left out of the
/// rotation.
pub const BUILTIN: &[Builtin] = &[
    builtin!("IndustrialZone", true),
    builtin!("City", true),
    builtin!("TrainTracks", true),
    builtin!("CliffsideBeach", true),
    builtin!("Overpass", true),
    builtin!("StarGate", true),
    builtin!("Spectre", true),
    builtin!("Tunnel", true),
    builtin!("DeepDarkNight", true),
    builtin!("WarpGate", false),
    builtin!("Reference", false),
    builtin!("TestLevel", false),
    builtin!("CurveTestLevel", false),
];

/// The built-in level called `name` (case-insensitive, `.html` allowed).
pub fn builtin(name: &str) -> Option<&'static Builtin> {
    let name = name.strip_suffix(".html").unwrap_or(name);
    BUILTIN.iter().find(|b| b.name.eq_ignore_ascii_case(name))
}

/// Names of the levels in the rotation.
pub fn rotation_names() -> Vec<&'static str> {
    BUILTIN
        .iter()
        .filter(|b| b.rotates)
        .map(|b| b.name)
        .collect()
}

impl Level {
    /// Parse a built-in level by name.
    pub fn builtin(name: &str) -> Option<Result<Level, LevelError>> {
        builtin(name).map(|b| Level::parse(b.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtins_parse_and_lookup_is_lenient() {
        assert_eq!(BUILTIN.len(), 13);
        for b in BUILTIN {
            Level::parse(b.text).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        }
        assert_eq!(
            builtin("industrialzone").map(|b| b.name),
            Some("IndustrialZone")
        );
        assert_eq!(builtin("Tunnel.html").map(|b| b.name), Some("Tunnel"));
        assert!(builtin("nope").is_none());
        assert_eq!(rotation_names().len(), 9);
        assert_eq!(rotation_names()[0], "IndustrialZone");
        assert!(!rotation_names().contains(&"Reference"));
        assert!(!rotation_names().contains(&"WarpGate"));
        assert!(rotation_names().contains(&"StarGate"));
        let level = Level::builtin("City").unwrap().unwrap();
        assert_eq!(level.name, "The City");
    }

    #[test]
    fn dialog_order_is_industrial_zone_then_richest_first() {
        assert_eq!(
            rotation_names(),
            [
                "IndustrialZone",
                "City",
                "TrainTracks",
                "CliffsideBeach",
                "Overpass",
                "StarGate",
                "Spectre",
                "Tunnel",
                "DeepDarkNight",
            ]
        );
        // The rotating levels come before the ones left out.
        let first_out = BUILTIN.iter().position(|b| !b.rotates).unwrap();
        assert!(BUILTIN[first_out..].iter().all(|b| !b.rotates));
    }
}
