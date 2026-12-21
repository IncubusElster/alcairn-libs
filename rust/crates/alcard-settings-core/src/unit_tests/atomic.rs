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
fn package_only_check_uses_the_default_base_and_shows_solver_changes() {
    let mut state = json!({
        "deployments":[{"booted":true,"base_digest":"sha256:reserve"},
            {"default":true,"version":"r3","checksum":"layered","base_digest":"sha256:base","packages":["jq"]}],
        "available":{"version":"r3","checksum":"base","packages":{
            "jq":["1.7-r0","1.7-r1"], "new-lib":[null,"2"], "old-lib":["1",null]}}
    });
    let rows = rows_from_status(&state).unwrap();
    assert!(!rows.iter().any(|r| r.key == "s.os_available"));
    assert!(rows.iter().any(|r| r.key == "s.os_apk_changes"));
    for text in ["jq  1.7-r0 → 1.7-r1", "new-lib  — → 2", "old-lib  1 → —"] {
        assert!(rows
            .iter()
            .any(|r| r.value == text && matches!(r.action, Action::Read)));
    }
    assert!(rows.iter().any(|r| r.key == "s.os_later"));
    // A distinct OS commit can have the same version label.
    state["available"]["checksum"] = json!("next");
    let mixed = rows_from_status(&state).unwrap();
    assert!(mixed.iter().any(|r| r.key == "s.os_available"));
    assert!(mixed.iter().any(|r| r.value.starts_with("jq  ")));
    assert!(!mixed.iter().any(|r| r.value.contains("-lib")));
}

#[test]
fn unknown_transfer_size_is_not_reported_as_zero() {
    let phase = Some("Downloading system content");
    let transfer = json!({"bytes":1048576,"delta_bytes":2097152});
    assert_eq!(transfer_percent(phase, &transfer), None);
    assert_eq!(
        progress_text(Locale::Ru, phase, &transfer),
        "Скачиваем обновление…\nПолучено 1.0 MiB"
    );
    assert_eq!(
        transfer_percent(phase, &json!({"bytes":50,"total_bytes":100})),
        Some(50)
    );
}

#[test]
fn show_percentage_for_reported_units_only() {
    assert_eq!(
        transfer_percent(
            Some("Checking release metadata"),
            &json!({"objects_requested":10,"objects_fetched":4})
        ),
        None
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
    assert!(rows[..3]
        .iter()
        .all(|r| matches!(r.action, Action::Caption)));
    assert_eq!(rows[2].value, "3.25");
    assert!(rows.iter().any(|r| matches!(&r.action, Action::Confirm(Operation::Atomic(UpdateAction::Channel), value) if value == "stable")));
    assert!(!rows
        .iter()
        .any(|r| matches!(&r.action, Action::Confirm(_, value) if value == "3.25")));
}

#[test]
fn list_only_other_channels_declared_by_the_device() {
    let state = json!({"target":{"name":"test","channels":{"3.26":{}, "dev":{}}},
        "channel":"dev", "deployments":[{"default":true,"version":"v1"}]});
    let rows = channel_rows(&state).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.value.as_str()).collect::<Vec<_>>(),
        ["test", "v1", "dev", "3.26"]
    );
}

#[test]
fn cold_metadata_reports_received_bytes_without_guessing_the_total() {
    let phase = Some("Checking release metadata");
    let mut transfer = json!({"bytes":459,"delta_parts":9,"delta_fetched":3});
    assert_eq!(
        progress_text(Locale::Ru, phase, &Value::Null),
        "Проверка метаданных выпуска"
    );
    assert_eq!(
        progress_text(Locale::Ru, phase, &transfer),
        "Проверка метаданных выпуска\nПолучено 459 B"
    );
    assert_eq!(transfer_percent(phase, &transfer), None);
    transfer["total_bytes"] = json!(918);
    assert!(progress_text(Locale::Ru, phase, &transfer).ends_with("459 B / 918 B"));
    assert_eq!(transfer_percent(phase, &transfer), Some(50));
    let indexes = Some("Refreshing APK indexes");
    assert_eq!(
        progress_text(Locale::Ru, indexes, &transfer),
        "Обновление индексов APK"
    );
    assert_eq!(transfer_percent(indexes, &transfer), None);
}

#[test]
fn prepared_staged_and_external_lock_suppress_mutations() {
    let mut state =
        json!({"state":"busy","deployments":[{"default":true,"booted":true,"version":"old"}]});
    assert!(rows_from_status(&state)
        .unwrap()
        .iter()
        .any(|r| r.key == "s.os_busy"));
    assert!(channel_rows(&state)
        .unwrap()
        .iter()
        .any(|r| r.key == "s.os_busy"));
    state["state"] = json!("idle");
    state["reboot_required"] = json!(true);
    state["prepared"] = json!({"version":"new","locked":true});
    for _ in 0..2 {
        let rows = rows_from_status(&state).unwrap();
        assert!(rows.iter().any(|r| r.value == "new"));
        assert!(!rows
            .iter()
            .any(|r| r.key == "s.os_later" || r.key == "s.os_reboot"));
        state["prepared"] = Value::Null;
        state["deployments"]
            .as_array_mut()
            .unwrap()
            .push(json!({"staged":true,"version":"new"}));
    }
}

#[test]
fn prepared_actions_and_recovery_are_mutually_exclusive() {
    let mut state = json!({"deployments":[{"default":true,"booted":true,"version":"old"}],
        "prepared":{"version":"new","locked":true,"commit":"a".repeat(64)}});
    let rows = rows_from_status(&state).unwrap();
    assert!(rows.iter().any(|r| r.key == "s.os_finalize"));
    assert!(rows.iter().any(|r| r.key == "s.os_cancel_stage"));
    state["recovery_required"] = true.into();
    let rows = rows_from_status(&state).unwrap();
    assert!(rows.iter().any(|r| r.key == "s.os_recovery"));
    assert!(rows.iter().all(|r| matches!(r.action, Action::Read)));
}

#[test]
fn package_versions_do_not_expose_artifact_checksums() {
    for changes in [
        json!({"tool":["1 x86_64 Q1abc","2 x86_64 Q1def"]}),
        json!({"tool":[{"version":"1","checksum":"Q1abc"},{"version":"2","checksum":"Q1def"}]}),
    ] {
        let rows = package_changes(&changes, true, &[]);
        assert_eq!(rows[0].value, "tool  1 → 2");
    }
}

#[test]
fn signed_history_and_alternate_transport_for_current_channel() {
    let s = json!({"channel":"dev","target":{"remote":"test","channels":{"dev":{"branch":"branch","image":"registry:example.org/test:dev"}}},
        "releases":[{"version":"3.25.1-rc1"}],"deployments":[{"default":true,"origin":"test:branch@registry:example.org/test:dev"}]});
    let rows = channel_rows(&s).unwrap();
    assert!(rows
        .iter()
        .any(|r| r.key == "s.os_transport" && r.value == "OSTree"));
    assert!(rows
        .iter()
        .any(|r| r.key == "s.os_release" && r.value == "3.25.1-rc1"));
}
