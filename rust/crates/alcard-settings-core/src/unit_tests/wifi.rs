use super::*;

#[test]
fn wifi_credentials_follow_security_not_system_profile_permissions() {
    let (_, rows) = wifi_rows("wlan0", ":Cafe\\:A:WPA2 WPA3:82\n:B:WEP:71\n:C:WPA3:66\n:D:--:45\n:E::31\n:F:OWE:24\n:G:WPA2 802.1X:14\n:H:OWE-TM:8\n:Cafe\\:A:WPA2:2");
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
    use crate::settings::services::personal_profile;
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

#[test]
fn active_ssid_is_separate_from_nearby_even_if_the_profile_has_a_custom_name() {
    let devices = [
        network::fields("wlan0:wifi:connected:Office:uuid1:/active/1"),
        network::fields("eth0:ethernet:connected:Wired:uuid2:/active/2"),
    ];
    let rows = overview(&devices, Some(true), |_| {
        Ok(":My AP:WPA2:94\n:Guest:--:23\n*:My AP:WPA2:62\n:Guest:--:78\n::WPA:35".into())
    });
    assert!(matches!(rows[0].action, Action::Open(Page::Profiles)));
    assert_eq!(rows[1].key, "s.net_current");
    assert_eq!(rows[2].value, "My AP · wlan0");
    assert!(
        matches!(&rows[2].action,Action::Connected {wifi:true, uuid,active_path,..} if uuid=="uuid1" && active_path=="/active/1")
    );
    assert!(matches!(
        rows[3].action,
        Action::Connected { wifi: false, .. }
    ));
    assert_eq!(rows[4].key, "s.net_available");
    assert!(matches!(rows[1].action, Action::Caption) && matches!(rows[4].action, Action::Caption));
    assert_eq!(rows[5].value, "Guest · 78% --");
    assert_eq!(rows[6].key, "s.radio");
    assert_eq!(rows.len(), 7);
}

#[test]
fn offline_links_and_scan_failures_keep_the_other_controls() {
    let devices = [
        network::fields("wlan0:wifi:disconnected:::"),
        network::fields("eth0:ethernet:disconnected:::"),
        network::fields("wlan1:wifi:unmanaged:::"),
    ];
    let rows = overview(&devices, Some(false), |_| panic!("radio is off"));
    assert_eq!(rows[2].key, "s.net_offline");
    assert!(
        matches!(&rows[4].action,Action::Confirm(Operation::ActivateDevice(iface),_) if iface=="eth0")
    );
    assert!(matches!(&rows[5].action,Action::Apply(Operation::Radio,next) if next=="on"));
    let rows = overview(&devices, Some(true), |iface| {
        assert_eq!(iface, "wlan0");
        Err(io::Error::other("scan"))
    });
    assert!(matches!(rows[0].action, Action::Open(Page::Profiles)));
    assert_eq!(rows[4].key, "s.unavailable");
    assert!(matches!(
        rows[5].action,
        Action::Confirm(Operation::ActivateDevice(_), _)
    ));
}

#[test]
fn forget_is_wifi_only_and_targets_the_profile_uuid() {
    for wifi in [true, false] {
        let rows = menu("uuid-a", wifi, "Home", true);
        assert_eq!(rows.iter().any(|r|matches!(&r.action,Action::Confirm(Operation::Profile{uuid,field:"forget"},_) if uuid=="uuid-a")),wifi);
    }
}
