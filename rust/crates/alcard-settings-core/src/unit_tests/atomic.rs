use super::*;
use serde_json::json;

#[test]
fn offer_both_reboot_choices_only_with_an_available_update() {
    let mut state = json!({"deployments":[{"booted":true,"default":true,"version":"rc6"}]});
    assert_eq!(rows_from_status(&state).unwrap().len(), 2);
    state["available"] = json!({"version":"rc7"});
    let rows = rows_from_status(&state).unwrap();
    assert!(rows.iter().any(|r| r.value == "rc7"));
    for action in [UpdateAction::Install, UpdateAction::InstallAndReboot] {
        assert!(rows
            .iter()
            .any(|r| matches!(r.action,Action::Confirm(Operation::Atomic(a),_) if a == action)));
    }
    state["transaction"] = json!({"phase":"Checking release metadata"});
    assert!(rows_from_status(&state)
        .unwrap()
        .iter()
        .all(|r| matches!(r.action, Action::Read)));
}

#[test]
fn unknown_transfer_size_is_not_reported_as_zero() {
    let transfer = json!({"bytes": 1048576, "delta_bytes":0});
    assert!(!progress_text(Locale::En, None, &transfer).contains('Δ'));
    assert!(
        progress_text(Locale::Ru, None, &json!({"bytes":0,"delta_bytes":2097152}))
            .contains("Δ 2.0 MiB")
    );
}

#[test]
fn show_percentage_for_reported_units_only() {
    assert_eq!(
        transfer_percent(
            Some("Checking release metadata"),
            &json!({"objects_requested":10,"objects_fetched":4})
        ),
        Some(40)
    );
    let transfer = json!({"delta_parts": 4,"delta_fetched":1});
    assert_eq!(
        transfer_percent(Some("Downloading system content"), &transfer),
        Some(25)
    );
    assert_eq!(
        transfer_percent(Some("Preparing next deployment"), &transfer),
        None
    );
    assert_eq!(
        transfer_percent(
            Some("Downloading system content"),
            &json!({"delta_parts":0,"delta_fetched":0})
        ),
        None
    );
}

#[test]
fn bootloader_only_update_offers_the_system_install_action() {
    let state = json!({"deployments":[{"booted":true,"default":true,"version":"current"}],"boot_update":true});
    let rows = rows_from_status(&state).unwrap();
    assert!(rows.iter().any(|r| matches!(
        r.action,
        Action::Confirm(Operation::Atomic(UpdateAction::Install), _)
    )));
}

#[test]
fn selection_uses_next_boot_origin_and_confirms_switch() {
    let state = json!({"deployments":[
        {"booted":true,"origin":"alcard-rc:releases/v5/channels/dev/alcard-console"},
        {"default":true,"origin":"alcard-rc:releases/v5/channels/3.25/alcard-console"}
    ]});
    let rows = channel_rows(&state).unwrap();
    assert_eq!(rows[0].value, "3.25");
    assert!(rows.iter().any(|r| matches!(&r.action, Action::Confirm(Operation::Atomic(UpdateAction::Channel), value) if value == "stable")));
    assert!(!rows
        .iter()
        .any(|r| matches!(&r.action, Action::Confirm(_, value) if value == "3.25")));
}
