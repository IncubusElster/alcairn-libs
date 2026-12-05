use super::{row, Action, Control, Edit, Operation, Row};
use crate::settings::{flatpak::CLIENT, services::output};
use std::{collections::BTreeMap, io, time::Duration};
use zbus::{connection::Builder, Connection, Proxy};

const STORE: &str = "org.freedesktop.impl.portal.PermissionStore";
const DOCS: &str = "org.freedesktop.portal.Documents";
async fn session() -> zbus::Result<Connection> {
    Builder::session()
        .method_timeout(Duration::from_secs(12))
        .build()
        .await
}
async fn store(c: &Connection) -> zbus::Result<Proxy<'_>> {
    Proxy::new(
        c,
        STORE,
        "/org/freedesktop/impl/portal/PermissionStore",
        STORE,
    )
    .await
}
async fn documents(c: &Connection) -> zbus::Result<Proxy<'_>> {
    Proxy::new(c, DOCS, "/org/freedesktop/portal/documents", DOCS).await
}

fn choices(table: &str, id: &str) -> &'static [&'static str] {
    match (table, id) {
        ("screenshot", "screenshot")
        | ("wallpaper", "wallpaper")
        | ("background", "background") => &["no", "yes", "ask"],
        ("devices", "camera" | "microphone" | "speakers")
        | ("notifications", "notification")
        | ("gamemode", "gamemode")
        | ("realtime", "realtime") => &["no", "yes"],
        ("location", "location") => &["NONE", "COUNTRY", "CITY", "NEIGHBORHOOD", "STREET", "EXACT"],
        _ => &[],
    }
}
type Grants = BTreeMap<String, Vec<String>>;
async fn rights(proxy: &Proxy<'_>, id: &str, app: &str) -> zbus::Result<Vec<String>> {
    let (_, mut apps): (Vec<u8>, Grants) = proxy.call("Info", &(id,)).await?;
    Ok(apps.remove(app).unwrap_or_default())
}

pub(super) fn rows(app: &str, docs: bool) -> io::Result<Vec<Row>> {
    // permission-show discovers permission tables using Flatpak's own layout.
    // Only use its resource identifiers; read the actual string arrays over D-Bus.
    let list = if docs {
        String::new()
    } else {
        output(CLIENT, &["permission-show", app])?
    };
    zbus::block_on(async {
        let conn = session().await?;
        let mut rows = Vec::new();
        if docs {
            let portal = documents(&conn).await?;
            let items: BTreeMap<String, Vec<u8>> = portal.call("List", &(app,)).await?;
            for (id, path) in items {
                let permissions = rights(&portal, &id, app).await?;
                if permissions.is_empty() {
                    continue;
                }
                let name = String::from_utf8_lossy(path.strip_suffix(&[0]).unwrap_or(&path));
                let basename = std::path::Path::new(name.as_ref())
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&name);
                let detail = format!("{basename} · {} · {name} [{id}]", permissions.join(", "));
                rows.push(row(
                    "ac.revoke",
                    detail,
                    Action::Confirm(
                        Operation::Access(Edit::Document {
                            app: app.into(),
                            id,
                        }),
                        String::new(),
                    ),
                ));
            }
        } else {
            let portal = store(&conn).await?;
            for line in list.lines() {
                let mut cols = line.split('\t');
                let (Some(table), Some(id), Some(owner)) = (cols.next(), cols.next(), cols.next())
                else {
                    continue;
                };
                if owner != app || table == "documents" {
                    continue;
                }
                let values: Vec<String> = portal.call("GetPermission", &(table, id, app)).await?;
                if (table, id) == ("inhibit", "inhibit") {
                    for flag in ["logout", "switch", "suspend", "idle"] {
                        let c = Control {
                            current: if values.iter().any(|p| p == flag) {
                                "on"
                            } else {
                                "off"
                            }
                            .into(),
                            edit: Edit::Inhibit {
                                app: app.into(),
                                flag: flag.into(),
                            },
                            options: &["off", "on"],
                            reset: true,
                            text: false,
                            origin: "ac.portal_source",
                            detail: format!("{table}/{id} · {flag}"),
                        };
                        rows.push(row("", format!("inhibit/{flag}"), Action::Inline(c)));
                    }
                    continue;
                }
                let control = Control {
                    current: values.first().cloned().unwrap_or_default(),
                    options: choices(table, id),
                    origin: "ac.portal_source",
                    detail: format!("{table}/{id}\n{}", values.join(", ")),
                    edit: Edit::Decision {
                        app: app.into(),
                        table: table.into(),
                        id: id.into(),
                    },
                    reset: true,
                    text: false,
                };
                let label = match (table, id) {
                    ("devices", "camera") => "ac.camera",
                    ("location", "location") => "ac.location",
                    ("notifications", "notification") => "ac.notifications",
                    ("screenshot", "screenshot") => "ac.screenshot",
                    ("background", "background") => "ac.background",
                    ("wallpaper", "wallpaper") => "ac.wallpaper",
                    _ => "",
                };
                let name = if label.is_empty() {
                    format!("{table}/{id}")
                } else {
                    String::new()
                };
                rows.push(row(label, name, Action::Inline(control)));
            }
        }
        Ok::<_, zbus::Error>(rows)
    })
    .map_err(io::Error::other)
}

pub(super) fn decision(app: &str, table: &str, id: &str, value: &str) -> io::Result<()> {
    if table == "documents" || (value != "inherit" && !choices(table, id).contains(&value)) {
        return Err(io::Error::other("Unknown decision"));
    }
    zbus::block_on(async {
        let conn = session().await?;
        let proxy = store(&conn).await?;
        if value == "inherit" {
            proxy.call("DeletePermission", &(table, id, app)).await
        } else {
            let mut old: Vec<String> = proxy.call("GetPermission", &(table, id, app)).await?;
            if old.is_empty() {
                old.push(value.into())
            } else {
                old[0] = value.into()
            }
            if (table, id) == ("location", "location") && old.len() == 1 {
                old.push("0".into());
            }
            proxy
                .call("SetPermission", &(table, false, id, app, old))
                .await
        }
    })
    .map_err(io::Error::other)
}
pub(super) fn revoke(app: &str, id: &str) -> io::Result<()> {
    zbus::block_on(async {
        let conn = session().await?;
        let proxy = documents(&conn).await?;
        let current = rights(&proxy, id, app).await?;
        if current.is_empty() {
            return Ok(());
        }
        proxy.call("RevokePermissions", &(id, app, current)).await
    })
    .map_err(io::Error::other)
}

pub(super) fn inhibit(app: &str, flag: &str, value: &str) -> io::Result<()> {
    if value == "inherit" {
        return decision(app, "inhibit", "inhibit", value);
    }
    if !["logout", "switch", "suspend", "idle"].contains(&flag) || !["on", "off"].contains(&value) {
        return Err(io::Error::other("Invalid inhibit rule"));
    }
    zbus::block_on(async {
        let conn = session().await?;
        let proxy = store(&conn).await?;
        let mut flags: Vec<String> = proxy
            .call("GetPermission", &("inhibit", "inhibit", app))
            .await?;
        flags.retain(|f| f != flag && !f.is_empty());
        if value == "on" {
            flags.push(flag.into())
        }
        proxy
            .call("SetPermission", &("inhibit", false, "inhibit", app, flags))
            .await
    })
    .map_err(io::Error::other)
}
