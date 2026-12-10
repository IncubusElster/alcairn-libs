// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn paired_devices_appear_once_even_outside_scan_range() {
    let rows = bluetooth_groups(
        "Device A Known\nDevice B Offline",
        "Device A Known\nDevice C New",
    );
    let labels: Vec<_> = rows.iter().map(|r| (r.key, r.value.as_str())).collect();
    assert_eq!(
        labels,
        [
            ("s.bt_paired", ""),
            ("", "Known"),
            ("", "Offline"),
            ("s.bt_available", ""),
            ("", "New")
        ]
    );
    assert!(matches!(rows[0].action, Action::Caption));
}

#[test]
fn actions_follow_each_independent_bluez_flag() {
    for (paired, connected, actions) in [
        ("no", "no", vec!["s.pair"]),
        ("no", "yes", vec!["s.disconnect", "s.pair"]),
        ("yes", "no", vec!["s.activate", "s.forget"]),
        ("yes", "yes", vec!["s.disconnect", "s.forget"]),
    ] {
        let rows = bluetooth_device(
            "00:11:22:33:44:55",
            &format!("Paired: {paired}\nConnected: {connected}"),
        );
        let keys: Vec<_> = rows
            .iter()
            .filter(|r| !matches!(r.action, Action::Read))
            .map(|r| r.key)
            .collect();
        assert_eq!(keys, actions);
    }
}
