use super::*;
use std::{env, fs, path::Path, thread};

#[test]
fn single_rule_replacement_preserves_unknowns_and_escaped_list_entries() {
    let original="[Other]\nfuture=a;b;\n[Context]\nfilesystems=~/a\\;b:ro;~/ab:rw;!host:reset;\nshared=ipc;if:ipc:has-wayland;network;\n[Environment]\nMODE=\n";
    let rule = Rule::new(Kind::File, "~/a;b");
    let text = keyfile::replace(original, &rule, "[Context]\nfilesystems=!~/a\\;b;\n");
    assert_eq!(keyfile::rules(&text)[&rule], "off");
    assert!(text.contains("future=a;b;") && text.contains("~/ab:rw;!host:reset;"));
    let text = keyfile::replace(&text, &Rule::new(Kind::Share, "ipc"), "");
    assert!(text.contains("shared=network;"));
    assert_eq!(keyfile::rules(&text)[&Rule::new(Kind::Env, "MODE")], "=");
}
#[test]
fn reset_clears_both_representations_of_an_environment_or_usb_override() {
    let raw="[Context]\nunset-environment=X;Y;\n[Environment]\nX=\nY=\n[USB Devices]\nenumerable-devices=vnd:1111;vnd:2222;\nhidden-devices=vnd:1111;\n";
    let env = Rule::new(Kind::Env, "X");
    let usb = Rule::new(Kind::Usb, "vnd:1111");
    let map = keyfile::rules(raw);
    assert_eq!(map[&env], "unset");
    assert_eq!(map[&usb], "off");
    let clean = keyfile::replace(&keyfile::replace(raw, &env, ""), &usb, "");
    assert!(!clean.contains("1111") && !keyfile::rules(&clean).contains_key(&env));
    assert!(clean.contains("Y=") && clean.contains("vnd:2222"));
}

#[test]
#[ignore = "requires tools/test-flatpak-access.sh and its disposable installation and session bus"]
fn isolated_flatpak_and_portals() {
    const APP: &str = "org.alcard.AccessTest";
    const PEER: &str = "org.alcard.AccessPeer";
    let fixture = env::var("ALCARD_FLATPAK_FIXTURE").expect("run tools/test-flatpak-access.sh");
    assert_eq!(
        Path::new(&env::var_os("XDG_DATA_HOME").unwrap()),
        Path::new(&fixture).join("data")
    );
    let cli = |args: &[&str]| super::super::services::output(flatpak::CLIENT, args).unwrap();
    let full = cli(&["info", "--user", "--show-ref", APP]);
    let install = InstalledRef {
        installation: "user".into(),
        reference: full.strip_prefix("app/").unwrap().into(),
    };
    let state = || Snapshot::read(&install, APP).unwrap();
    let change = |kind, name, value| {
        Edit::Rule(APP.into(), Rule::new(kind, name))
            .apply(value)
            .unwrap()
    };
    let add = |kind, v| Edit::Add(APP.into(), kind).apply(v).unwrap();
    let mut basic = Vec::new();
    state().fill(0, APP, &mut basic);
    assert!(basic.iter().any(|r|matches!(&r.action,Action::Inline(c) if c.detail=="wayland" && c.current=="on" && !c.reset && c.origin=="ac.declared")));
    cli(&["override", "--user", "--share=network"]);
    change(Kind::Share, "network", "off");
    assert!(!state()
        .effective
        .contains_key(&Rule::new(Kind::Share, "network")));
    change(Kind::Share, "network", "inherit");
    assert_eq!(state().effective[&Rule::new(Kind::Share, "network")], "on");
    change(Kind::Socket, "wayland", "off");
    change(Kind::Device, "dri", "off");
    thread::scope(|s| {
        for kind in [Kind::Device, Kind::Socket] {
            s.spawn(move || {
                change(
                    kind,
                    if kind == Kind::Device {
                        "input"
                    } else {
                        "cups"
                    },
                    "on",
                )
            });
        }
    });
    add(Kind::File, "~/a;b");
    change(Kind::File, "~/a;b", "create");
    change(Kind::File, "host:reset", "block-inherited");
    assert!(state()
        .user
        .contains_key(&Rule::new(Kind::File, "host:reset")));
    assert!(!state()
        .effective
        .contains_key(&Rule::new(Kind::File, "xdg-documents")));
    change(Kind::File, "host:reset", "inherit");
    assert_eq!(
        state().effective[&Rule::new(Kind::File, "xdg-documents")],
        "ro"
    );
    add(Kind::Usb, "vnd:1234");
    change(Kind::Usb, "vnd:1234", "off");
    for kind in [Kind::SessionBus, Kind::SystemBus, Kind::A11y] {
        add(kind, "org.example.Bus")
    }
    change(Kind::SessionBus, "org.example.Bus", "see");
    change(Kind::SystemBus, "org.example.Bus", "own");
    add(Kind::Persist, ".oldgame");
    add(Kind::Env, "NOTE=an=empty;value");
    change(Kind::Env, "MODE", "unset");
    change(Kind::Feature, "multiarch", "on");
    add(Kind::Policy, "demo.token=value");
    change(Kind::Policy, "demo.token=value", "off");
    let effective = state().effective;
    for (k, name, v) in [
        (Kind::File, "~/a;b", "create"),
        (Kind::Device, "input", "on"),
        (Kind::Socket, "cups", "on"),
        (Kind::SessionBus, "org.example.Bus", "see"),
        (Kind::SystemBus, "org.example.Bus", "own"),
        (Kind::Persist, ".oldgame", "on"),
        (Kind::Env, "NOTE", "=an=empty;value"),
        (Kind::Env, "MODE", "unset"),
        (Kind::Feature, "multiarch", "on"),
        (Kind::Usb, "vnd:1234", "off"),
    ] {
        assert_eq!(
            effective.get(&Rule::new(k, name)).map(String::as_str),
            Some(v),
            "{k:?} {name}"
        );
    }
    assert_eq!(
        state().user[&Rule::new(Kind::A11y, "org.example.Bus")],
        "own"
    );
    let before = cli(&["override", "--user", "--show", APP]);
    assert!(Edit::Add(APP.into(), Kind::SessionBus)
        .apply("invalid")
        .is_err());
    assert_eq!(before, cli(&["override", "--user", "--show", APP]));
    change(Kind::Env, "MODE", "inherit");
    assert_eq!(
        state().effective[&Rule::new(Kind::Env, "MODE")],
        "=original"
    );

    for app in [APP, PEER] {
        cli(&["permission-set", "devices", "camera", app, "yes"]);
    }
    cli(&[
        "permission-set",
        "location",
        "location",
        APP,
        "CITY",
        "12345",
    ]);
    cli(&["permission-set", "custom", "opaque", APP, "v1", "v2"]);
    cli(&[
        "permission-set",
        "inhibit",
        "inhibit",
        APP,
        "idle",
        "suspend",
    ]);
    let file = Path::new(&fixture).join("shared.txt");
    fs::write(&file, "keep this file").unwrap();
    let exported = cli(&[
        "document-export",
        "--allow-read",
        "--app",
        APP,
        file.to_str().unwrap(),
    ]);
    let doc_id = Path::new(&exported)
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    zbus::block_on(async {
        let c = zbus::Connection::session().await.unwrap();
        let p = zbus::Proxy::new(
            &c,
            "org.freedesktop.portal.Documents",
            "/org/freedesktop/portal/documents",
            "org.freedesktop.portal.Documents",
        )
        .await
        .unwrap();
        p.call::<_, _, ()>("GrantPermissions", &(doc_id, PEER, vec!["read"]))
            .await
            .unwrap();
    });
    let page = rows(&install, 127).unwrap();
    assert_eq!(
        page.iter()
            .filter(|r| matches!(r.action, Action::Group(_)))
            .count(),
        7
    );
    let get = |table: &str, id: &str| {
        page.iter().find_map(|r|match &r.action{Action::Inline(c) if matches!(&c.edit,Edit::Decision{table:t,id:i,..} if t==table && i==id)=>Some(c),_=>None}).unwrap()
    };
    get("devices", "camera").edit.apply("no").unwrap();
    get("location", "location").edit.apply("STREET").unwrap();
    assert!(cli(&["permission-show", APP]).contains("STREET,12345"));
    assert!(get("custom", "opaque").options.is_empty());
    get("custom", "opaque").edit.apply("inherit").unwrap();
    assert!(!cli(&["permission-show", APP]).contains("opaque"));
    let c = page
        .iter()
        .find_map(|r| match &r.action {
            Action::Inline(c) if matches!(&c.edit,Edit::Inhibit{flag,..} if flag=="idle") => {
                Some(c)
            }
            _ => None,
        })
        .unwrap();
    c.edit.apply("off").unwrap();
    assert!(cli(&["permission-show", APP])
        .lines()
        .any(|l| l.contains("inhibit") && l.contains("suspend") && !l.contains("idle")));
    let doc_rows = portals::rows(APP, true).expect("list document grants");
    assert!(
        !doc_rows.is_empty(),
        "missing grant: {:?}",
        cli(&["documents", "--columns=id,application,permissions", APP])
    );
    let doc = page
        .iter()
        .find_map(|r| match &r.action {
            Action::Confirm(Operation::Access(e @ Edit::Document { .. }), _)
                if r.value.contains("shared.txt") =>
            {
                Some(e)
            }
            _ => None,
        })
        .unwrap();
    Edit::Reset(APP.into()).apply("").unwrap();
    assert!(state().user.is_empty() && cli(&["permission-show", APP]).contains("camera"));
    assert!(!portals::rows(APP, true).unwrap().is_empty());
    doc.apply("").unwrap();
    assert!(portals::rows(APP, true).unwrap().is_empty());
    assert!(portals::rows(PEER, true)
        .unwrap()
        .iter()
        .any(|r| r.value.contains("shared.txt")));
    assert_eq!(fs::read_to_string(file).unwrap(), "keep this file");
    get("devices", "camera").edit.apply("inherit").unwrap();
    assert!(!cli(&["permission-show", APP]).contains("camera"));
    assert!(cli(&["permission-show", PEER]).contains("yes"));
}
