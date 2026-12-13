use super::*;

#[test]
fn wifi_credentials_follow_security_not_system_profile_permissions() {
    let rows = wifi_rows("wlan0", "Cafe\\:A:WPA2 WPA3:82\nB:WEP:71\nC:WPA3:66\nD:--:45\nE::31\nF:OWE:24\nG:WPA2 802.1X:14\nH:OWE-TM:8\nCafe\\:A:WPA2:2");
    assert_eq!(rows.len(), 8);
    for row in &rows[..3] {
        let Action::Password(op @ Operation::Wifi { iface, ssid }) = &row.action else {
            panic!("expected a masked network password");
        };
        assert_eq!(iface, "wlan0");
        assert!(row.value.starts_with(ssid));
        assert!(op.terminal_command("fixture-password").unwrap().is_none());
        assert!(op.graphical_command("fixture-password").unwrap().is_none());
    }
    for row in &rows[3..] {
        assert!(
            matches!(&row.action, Action::Confirm(Operation::Wifi { .. }, input) if input.is_empty())
        );
    }
}

#[test]
fn only_a_single_matching_owner_is_personal() {
    use super::super::services::personal_profile;
    assert!(personal_profile("user:alice", "alice"));
    assert!(personal_profile("user:alice:", "alice"));
    for acl in [
        "",
        "--",
        "user:alice2",
        "user:bob:",
        "user:alice:,user:bob:",
    ] {
        assert!(!personal_profile(acl, "alice"));
    }
}
