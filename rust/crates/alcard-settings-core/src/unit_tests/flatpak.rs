use super::*;

#[test]
fn one_application_per_id_keeps_each_branch_and_installation() {
    let list = "game.OpenGalaxy.App/aarch64/stable\tuser\tOpenGalaxy\ngame.OpenGalaxy.App/aarch64/stable\tsystem\tOpenGalaxy\ngame.OpenGalaxy.App/aarch64/beta\tuser\tOpenGalaxy";
    let rows = app_rows(list).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].value, "OpenGalaxy");
    let Action::Open(Page::FlatpakApp(installs)) = &rows[0].action else {
        panic!()
    };
    assert_eq!(installs.len(), 3);
    let details = details(installs);
    for install in installs {
        for effective in [true, false] {
            assert!(details.iter().any(|r| matches!(&r.action, Action::Open(Page::FlatpakPermissions(target, e)) if target == install && *e == effective)));
        }
    }
    assert_eq!(app_rows("").unwrap()[0].key, "s.no_flatpaks");
    assert!(app_rows("unexpected output").is_err());
}

#[test]
fn shows_only_sandbox_grants_with_bus_scope_and_escaped_paths() {
    let rows = permission_rows("[Application]\ncommand=game\n[Context]\n# sockets=ignored\nsockets = wayland;pulseaudio;\nfilesystems=!home;~/a\\;b:ro;\n[Environment]\nPRIVATE=value\n[Session Bus Policy]\norg.example.X=talk\n[System Bus Policy]\norg.example.X=none\n[USB Devices]\nenumerable=vnd:1234;\n");
    let values: Vec<_> = rows.iter().map(|r| (r.key, r.value.as_str())).collect();
    assert_eq!(
        values,
        [
            ("s.fp_sockets", "wayland"),
            ("s.fp_sockets", "pulseaudio"),
            ("s.fp_files", "!home"),
            ("s.fp_files", "~/a\\;b:ro"),
            ("s.fp_session_bus", "org.example.X  talk"),
            ("s.fp_system_bus", "org.example.X  none"),
            ("", "USB enumerable  vnd:1234")
        ]
    );
    assert_eq!(
        permission_rows("[Application]\nname=example")[0].key,
        "s.no_permissions"
    );
}
