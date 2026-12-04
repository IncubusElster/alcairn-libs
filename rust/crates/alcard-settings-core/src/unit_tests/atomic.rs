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
fn only_active_delta_parts_have_a_percentage() {
    let transfer = json!({"delta_parts": 4,"delta_fetched":1});
    assert_eq!(
        delta_percent(Some("Downloading system content"), &transfer),
        Some(25)
    );
    assert_eq!(
        delta_percent(Some("Preparing next deployment"), &transfer),
        None
    );
    assert_eq!(
        delta_percent(
            Some("Downloading system content"),
            &json!({"delta_parts":0,"delta_fetched":0})
        ),
        None
    );
}
