use super::*;

#[test]
fn escaped_names_remain_single_fields() {
    assert_eq!(fields(r"wlan0:Café\: 1\\2"), ["wlan0", r"Café: 1\2"]);
    assert_eq!(fields("::"), ["", "", ""]);
    assert!(!valid_ssid("bad\nname"));
}

#[test]
fn strongest_access_point_ranks_each_visible_ssid() {
    assert_eq!(
        ranked_networks("A:9\nZ:10\nA:95\nB:80\n:99\nwrong:NaN"),
        ["A", "B", "Z"]
    );
}
