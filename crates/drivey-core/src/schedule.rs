//! Which level is on, and when the next one comes: a rotation with a fade
//! to the background between levels.  Pure and clocked by the caller, so
//! it is testable and the same for every window.

use std::time::Duration;

/// How long the fade out and the fade in each take.
pub const FADE: Duration = Duration::from_secs(1);

/// What the schedule wants shown right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Showing {
    /// The level's name.
    pub level: String,
    /// 0 = fully visible, 1 = faded to the background.
    pub fade: f32,
}

/// Where the rotation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Showing the level since the given time.
    Showing,
    /// Fading out; the next level appears when the fade completes.
    FadingOut,
    /// Fading in the new level.
    FadingIn,
}

/// The rotation.
#[derive(Debug, Clone)]
pub struct Schedule {
    names: Vec<String>,
    current: usize,
    /// The level after this one, picked ahead so it can be loaded ahead.
    next: usize,
    /// Minutes of each level; `None` = never switch.
    period: Option<Duration>,
    phase: Phase,
    phase_started: Duration,
    rng: fastrand::Rng,
}

impl Schedule {
    /// A rotation over `names` (at least one), `period` per level (`None`
    /// keeps the first pick forever), starting at a random level.  `now`
    /// is the caller's clock at start.
    pub fn new(names: Vec<String>, period: Option<Duration>, now: Duration, seed: u64) -> Self {
        let mut rng = fastrand::Rng::with_seed(seed);
        let names = if names.is_empty() {
            vec!["DeepDarkNight".to_string()]
        } else {
            names
        };
        let current = rng.usize(0..names.len());
        // One level never changes: no fade cycle either.
        let period = period.filter(|p| !p.is_zero() && names.len() > 1);
        let mut schedule = Schedule {
            names,
            current,
            next: current,
            period,
            phase: Phase::Showing,
            phase_started: now,
            rng,
        };
        schedule.next = schedule.pick_other();
        schedule
    }

    /// A schedule that shows one level forever.
    pub fn fixed(name: impl Into<String>, now: Duration) -> Self {
        Schedule::new(vec![name.into()], None, now, 0)
    }

    /// The level that is on (or coming on).
    pub fn level(&self) -> &str {
        &self.names[self.current]
    }

    /// The level that follows the one on, when there is a rotation: load
    /// it ahead and the switch costs nothing.
    pub fn upcoming(&self) -> Option<&str> {
        self.period.map(|_| self.names[self.next].as_str())
    }

    /// Advance the clock.  Returns the level to show and its fade, and
    /// `true` when the level just changed (the caller must load it).
    pub fn tick(&mut self, now: Duration) -> (Showing, bool) {
        let elapsed = now.saturating_sub(self.phase_started);
        let mut changed = false;
        let fade = match self.phase {
            Phase::Showing => {
                if let Some(period) = self.period
                    && elapsed >= period
                {
                    self.phase = Phase::FadingOut;
                    self.phase_started = now;
                }
                0.0
            }
            Phase::FadingOut => {
                if elapsed >= FADE {
                    self.pick_next();
                    changed = true;
                    self.phase = Phase::FadingIn;
                    self.phase_started = now;
                    1.0
                } else {
                    elapsed.as_secs_f32() / FADE.as_secs_f32()
                }
            }
            Phase::FadingIn => {
                if elapsed >= FADE {
                    self.phase = Phase::Showing;
                    self.phase_started = now;
                    0.0
                } else {
                    1.0 - elapsed.as_secs_f32() / FADE.as_secs_f32()
                }
            }
        };
        (
            Showing {
                level: self.level().to_string(),
                fade,
            },
            changed,
        )
    }

    /// Start a switch now (a key press, say).
    pub fn skip(&mut self, now: Duration) {
        if self.phase == Phase::Showing {
            self.phase = Phase::FadingOut;
            self.phase_started = now;
        }
    }

    /// Move on to the level picked ahead and pick the one after it.
    fn pick_next(&mut self) {
        self.current = self.next;
        self.next = self.pick_other();
    }

    /// Any level but the current one, at random; never the same twice in
    /// a row.
    fn pick_other(&mut self) -> usize {
        if self.names.len() < 2 {
            return self.current;
        }
        let mut other = self.rng.usize(0..self.names.len() - 1);
        if other >= self.current {
            other += 1;
        }
        other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upcoming_is_what_comes_next() {
        let names: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let mut s = Schedule::new(names, Some(Duration::from_secs(1)), Duration::ZERO, 7);
        let mut t = Duration::ZERO;
        for _ in 0..20 {
            let next = s.upcoming().expect("a rotation").to_string();
            assert_ne!(next, s.level());
            t += Duration::from_secs(1);
            assert!(!s.tick(t).1, "fading out, not switched yet");
            t += FADE;
            let (showing, changed) = s.tick(t);
            assert!(changed, "switch at {t:?}");
            assert_eq!(showing.level, next);
            t += FADE;
            s.tick(t);
        }
        assert!(Schedule::fixed("a", Duration::ZERO).upcoming().is_none());
    }

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    #[test]
    fn rotates_with_a_fade_and_never_repeats() {
        let names: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let mut s = Schedule::new(names, Some(secs(10.0)), secs(0.0), 1);
        let first = s.level().to_string();
        let (show, changed) = s.tick(secs(5.0));
        assert_eq!(
            (show.level.as_str(), show.fade, changed),
            (first.as_str(), 0.0, false)
        );
        // Period reached: fading out.
        let (show, changed) = s.tick(secs(10.0));
        assert_eq!(show.fade, 0.0);
        assert!(!changed);
        let (show, _) = s.tick(secs(10.5));
        assert!((show.fade - 0.5).abs() < 1e-6, "{}", show.fade);
        assert_eq!(show.level, first);
        // Fade done: a new level, fully faded, then fading in.
        let (show, changed) = s.tick(secs(11.0));
        assert!(changed);
        assert_ne!(show.level, first);
        assert_eq!(show.fade, 1.0);
        let second = show.level.clone();
        let (show, changed) = s.tick(secs(11.25));
        assert!(!changed);
        assert!((show.fade - 0.75).abs() < 1e-6);
        let (show, _) = s.tick(secs(12.0));
        assert_eq!(show.fade, 0.0);
        // Many rounds: never the same twice in a row.
        let mut last = second;
        let mut t = 12.0;
        for _ in 0..50 {
            t += 11.0;
            s.tick(secs(t));
            let (show, changed) = s.tick(secs(t + 1.0));
            assert!(changed, "{t}");
            assert_ne!(show.level, last);
            last = show.level;
            t += 2.0;
            s.tick(secs(t));
        }
    }

    #[test]
    fn fixed_and_skip() {
        let mut s = Schedule::fixed("x", secs(0.0));
        for i in 0..100 {
            let (show, changed) = s.tick(secs(f64::from(i) * 100.0));
            assert_eq!(show.level, "x");
            assert!(!changed);
        }
        // A single level with a period: no reloads, no fades.
        let mut one = Schedule::new(vec!["x".into()], Some(secs(1.0)), secs(0.0), 1);
        for i in 0..100 {
            let (show, changed) = one.tick(secs(f64::from(i) * 0.3));
            assert!(!changed);
            assert_eq!(show.fade, 0.0);
        }
        let mut s = Schedule::new(
            vec!["a".into(), "b".into()],
            Some(secs(1000.0)),
            secs(0.0),
            2,
        );
        let first = s.level().to_string();
        s.skip(secs(3.0));
        let (_, changed) = s.tick(secs(4.0));
        assert!(changed);
        assert_ne!(s.level(), first);
        // Skipping during a fade does nothing.
        s.skip(secs(4.1));
        let (show, _) = s.tick(secs(4.5));
        assert!(show.fade > 0.0);
    }

    #[test]
    fn empty_lists_and_zero_periods_are_safe() {
        let mut s = Schedule::new(Vec::new(), Some(Duration::ZERO), secs(0.0), 1);
        let (show, changed) = s.tick(secs(1e6));
        assert_eq!(show.level, "DeepDarkNight");
        assert!(!changed);
    }
}
