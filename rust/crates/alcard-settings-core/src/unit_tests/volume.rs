// SPDX-License-Identifier: GPL-3.0-or-later
use super::parse_volume;

#[test]
fn volume_percent_and_mute_are_independent() {
    for (text, expected) in [
        ("Volume: 0.00", (0, false)),
        ("Volume: 0.48 [MUTED]", (48, true)),
        ("Volume: 1.00", (100, false)),
        ("Volume: 1.15", (115, false)),
    ] {
        assert_eq!(parse_volume(text).unwrap(), expected);
    }
    for invalid in [
        "",
        "Volume: -0.10",
        "Volume: NaN",
        "Volume: inf",
        "Volume: ?",
    ] {
        assert!(parse_volume(invalid).is_err());
    }
}
