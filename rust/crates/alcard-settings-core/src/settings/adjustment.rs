// SPDX-License-Identifier: GPL-3.0-or-later
use super::{reload_shell, services::output, step_volume};
use crate::preferences::{ConfigSource, Overrides, Resolved, MAX_IDLE_SECONDS};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjustment {
    Volume,
    Brightness,
    Lock,
    ScreenOff,
    Low,
    Critical,
}

pub(super) fn brightness() -> io::Result<u32> {
    let data = output("/usr/bin/brightnessctl", &["-c", "backlight", "-m", "info"])?;
    data.split(',')
        .nth(3)
        .and_then(|s| s.strip_suffix('%'))
        .and_then(|s| s.parse().ok())
        .filter(|n| *n <= 100)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid backlight percentage"))
}

impl Adjustment {
    pub fn seconds(self) -> bool {
        matches!(self, Self::Lock | Self::ScreenOff)
    }

    pub(super) fn value(self, prefs: &Resolved) -> u32 {
        match self {
            Self::Lock => prefs.idle.lock_after_seconds,
            Self::ScreenOff => prefs.idle.screen_off_after_seconds,
            Self::Low => prefs.battery.low_percent.into(),
            Self::Critical => prefs.battery.critical_percent.into(),
            _ => unreachable!("not a Shell preference"),
        }
    }

    // Keep the panel readable even when the next step requires authorization.
    pub fn next_brightness(value: u32, up: bool) -> u32 {
        if up {
            (value + 5).min(100)
        } else {
            value.saturating_sub(5).max(5).min(value)
        }
    }

    pub fn step(self, up: bool) -> io::Result<u32> {
        if self == Self::Volume {
            return step_volume(up).map(u32::from);
        }
        let source = ConfigSource::from_environment(Overrides::default());
        let (level, changed) = self.step_preference(&source, up)?;
        if changed {
            reload_shell();
        }
        Ok(level)
    }

    fn step_preference(self, source: &ConfigSource, up: bool) -> io::Result<(u32, bool)> {
        let prefs = source.load().map_err(io::Error::other)?;
        let (group, key) = match self {
            Self::Lock => ("idle", "lock_after_seconds"),
            Self::ScreenOff => ("idle", "screen_off_after_seconds"),
            Self::Low => ("battery", "low_percent"),
            Self::Critical => ("battery", "critical_percent"),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Not a Shell preference",
                ))
            }
        };
        let current = self.value(&prefs);
        let candidate = if up {
            current + 5
        } else {
            current.saturating_sub(5)
        };
        let lock = prefs.idle.lock_after_seconds;
        let off = prefs.idle.screen_off_after_seconds;
        let next = match self {
            Self::Lock if off != 0 && (candidate == 0 || candidate > off) => current,
            Self::ScreenOff if lock == 0 || (current == 0 && !up) => 0,
            // Zero is disabled. Skip the forbidden interval between zero and lock.
            Self::ScreenOff if current == 0 && up => lock,
            Self::ScreenOff if !up && current == lock => 0,
            Self::ScreenOff => candidate.clamp(lock, MAX_IDLE_SECONDS),
            Self::Lock => candidate.min(MAX_IDLE_SECONDS),
            Self::Low if candidate <= u32::from(prefs.battery.critical_percent) => current,
            Self::Low => candidate.min(100),
            Self::Critical if candidate >= u32::from(prefs.battery.low_percent) => current,
            Self::Critical => candidate.max(1),
            _ => unreachable!(),
        };
        if next != current {
            source.save(Some(group), key, i64::from(next).into())?;
        }
        Ok((next, next != current))
    }
}

#[cfg(test)]
#[path = "../unit_tests/adjustment.rs"]
mod tests;
