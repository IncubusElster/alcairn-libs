// SPDX-License-Identifier: GPL-3.0-or-later
use super::{Adjustment::*, *};

#[test]
fn stepped_preferences_persist_and_respect_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shell.toml");
    let source = ConfigSource::new(Some(path.clone()), Overrides::default());
    let step = |c: Adjustment, up| {
        let (level, _) = c.step_preference(&source, up).unwrap();
        assert_eq!(level, c.value(&source.load().unwrap()));
        level
    };
    assert_eq!(step(Lock, true), 305);
    assert_eq!(step(ScreenOff, false), 355);
    assert_eq!(step(Low, false), 15);
    assert_eq!(step(Critical, true), 10);
    assert_eq!(step(Critical, true), 10);
    assert_eq!(step(Low, false), 15);
    std::fs::write(
        &path,
        "[idle]\nlock_after_seconds=10\nscreen_off_after_seconds=10\n",
    )
    .unwrap();
    assert_eq!(step(Lock, true), 10);
    assert_eq!(step(ScreenOff, false), 0);
    assert_eq!(step(ScreenOff, false), 0);
    assert_eq!(step(ScreenOff, true), 10);
    assert_eq!(step(ScreenOff, false), 0);
    assert_eq!(step(Lock, false), 5);
    assert_eq!(step(Lock, false), 0);
    assert_eq!(step(ScreenOff, true), 0);
    std::fs::write(
        &path,
        "[idle]\nlock_after_seconds=86399\nscreen_off_after_seconds=0\n",
    )
    .unwrap();
    assert_eq!(step(Lock, true), 86400);
    assert_eq!(step(ScreenOff, true), 86400);
    std::fs::write(&path, "[battery]\nlow_percent=2\ncritical_percent=7\n").unwrap();
    assert!(Low.step_preference(&source, true).is_err());
}

#[test]
fn backlight_steps_keep_a_visible_minimum() {
    for (start, up, end) in [
        (75, true, 80),
        (75, false, 70),
        (98, true, 100),
        (5, false, 5),
        (2, false, 2),
    ] {
        assert_eq!(Adjustment::next_brightness(start, up), end);
    }
}
