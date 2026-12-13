//! Read current system/service state into the shared settings row model.
use super::{
    services::{bt, file, nm, output, sinks},
    Action, Operation, Page, Row, SINK, WP,
};
use crate::{
    network,
    preferences::{self, ConfigSource, Overrides},
    theme::IconStyle,
};
use std::{fs, io, path::Path};

pub(super) fn row(key: &'static str, value: impl ToString, action: Action) -> Row {
    Row {
        key,
        value: value.to_string(),
        action,
    }
}
fn open(page: Page) -> Row {
    row(page.title(), "", Action::Open(page))
}
pub(super) fn read(key: &'static str, value: impl ToString) -> Row {
    row(key, value, Action::Read)
}
fn edit(key: &'static str, value: impl ToString, op: Operation) -> Row {
    row(key, value, Action::Edit(op))
}
fn choices(op: Operation, values: &[&str]) -> Action {
    Action::Select(op, values.iter().map(|s| s.to_string()).collect())
}
fn toggle(key: &'static str, enabled: bool, op: Operation) -> Row {
    row(
        key,
        if enabled { "on" } else { "off" },
        Action::Apply(op, if enabled { "off" } else { "on" }.into()),
    )
}
fn timezone_row() -> Row {
    let current = file("/etc/timezone");
    let op = Operation::System("timezone");
    match installed_timezones(&current) {
        Some(zones) => row("s.timezone", current, Action::Select(op, zones)),
        None => edit("s.timezone", current, op),
    }
}
pub fn installed_timezones(current: &str) -> Option<Vec<String>> {
    let table = fs::read_to_string("/usr/share/zoneinfo/zone.tab").ok()?;
    let mut zones: Vec<String> = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split('\t').nth(2))
        .map(str::to_owned)
        .collect();
    zones.push("Etc/UTC".into());
    if !current.is_empty() {
        zones.push(current.to_owned());
    }
    zones.sort();
    zones.dedup();
    Some(zones)
}
fn on_ntp() -> bool {
    ["chronyd", "ntpd"].iter().any(|s| {
        Path::new("/etc/runlevels/default").join(s).exists()
            || Path::new("/run/openrc/started").join(s).exists()
    })
}
fn layout_list() -> Vec<String> {
    let list = file("/etc/alcard-keyboards");
    if list.is_empty() {
        return vec!["us".into()];
    }
    list.split(',').map(String::from).collect()
}
fn zero_or_rows(rows: Vec<Row>) -> Vec<Row> {
    if rows.is_empty() {
        vec![read("s.none", "")]
    } else {
        rows
    }
}
fn device_names(output: &str) -> impl Iterator<Item = (&str, &str)> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("Device ")?.split_once(' '))
}

fn bluetooth_groups(paired: &str, devices: &str) -> Vec<Row> {
    let known: std::collections::BTreeMap<_, _> = device_names(paired).collect();
    let mut rows = vec![row("s.bt_paired", "", Action::Caption)];
    for (addr, name) in &known {
        rows.push(row("", name, Action::Open(Page::BtDevice((*addr).into()))));
    }
    rows.push(row("s.bt_available", "", Action::Caption));
    for (addr, name) in device_names(devices).filter(|(addr, _)| !known.contains_key(addr)) {
        rows.push(row("", name, Action::Open(Page::BtDevice(addr.into()))));
    }
    rows
}

fn bluetooth_device(addr: &str, info: &str) -> Vec<Row> {
    let property = |name: &str| info.lines().find_map(|l| l.trim().strip_prefix(name));
    let paired = property("Paired: ") == Some("yes");
    let connected = property("Connected: ") == Some("yes");
    let op = |cmd| Operation::Bluetooth(cmd, addr.to_owned());
    let mut rows = vec![read("s.device", addr)];
    for line in info.lines().map(str::trim).filter(|s| {
        s.starts_with("Name:") || s.starts_with("Paired:") || s.starts_with("Connected:")
    }) {
        rows.push(read("", line));
    }
    if connected {
        rows.push(row(
            "s.disconnect",
            "",
            Action::Apply(op("disconnect"), String::new()),
        ));
    }
    if !paired {
        rows.push(row(
            "s.pair",
            "",
            Action::Confirm(op("pair"), String::new()),
        ));
    } else {
        if !connected {
            rows.push(row(
                "s.activate",
                "",
                Action::Apply(op("connect"), String::new()),
            ));
        }
        rows.push(row(
            "s.forget",
            "",
            Action::Confirm(op("remove"), String::new()),
        ));
    }
    rows
}

fn wifi_rows(iface: &str, text: &str) -> Vec<Row> {
    use Operation as O;
    let mut seen = std::collections::HashSet::new();
    zero_or_rows(
        text.lines()
            .map(network::fields)
            .filter_map(|f| {
                let [ssid, security, signal] = f.as_slice() else {
                    return None;
                };
                if !network::valid_ssid(ssid) || !seen.insert(ssid.clone()) {
                    return None;
                }
                let op = O::Wifi {
                    iface: iface.into(),
                    ssid: ssid.clone(),
                };
                let action = if security.is_empty()
                    || security == "--"
                    || security
                        .split_whitespace()
                        .any(|kind| matches!(kind, "OWE" | "OWE-TM" | "802.1X"))
                {
                    Action::Confirm(op, String::new())
                } else {
                    Action::Password(op)
                };
                Some(row("", format!("{ssid} · {signal}% {security}"), action))
            })
            .collect(),
    )
}

pub fn rows(page: &Page) -> io::Result<Vec<Row>> {
    let session_file = if std::path::Path::new("/usr/lib/alcard/default-session").is_file() {
        "/usr/lib/alcard/default-session"
    } else {
        "/etc/alcard/default-session"
    };
    use Operation as O;
    Ok(match page {
        Page::Home => [
            Page::System,
            Page::Language,
            Page::Clock,
            Page::Network,
            Page::Bluetooth,
            Page::Power,
            Page::Sound,
            Page::Appearance,
        ]
        .into_iter()
        .chain(
            Path::new(super::flatpak::CLIENT)
                .is_file()
                .then_some(Page::Flatpaks),
        )
        .map(open)
        .collect(),
        Page::Boot => super::boot::rows()?,
        Page::Channels => super::atomic::channels()?,
        Page::Updates => super::atomic::rows()?,
        Page::Access(install, expanded) => super::access::rows(install, *expanded)?,
        Page::Flatpaks => super::flatpak::apps()?,
        Page::FlatpakApp(installs) => super::flatpak::details(installs),
        Page::FlatpakPermissions(install, effective) => {
            super::flatpak::permissions(install, *effective)?
        }
        Page::System => {
            let mut rows = vec![
                edit(
                    "home.hostname",
                    file("/etc/hostname"),
                    O::System("hostname"),
                ),
                read(
                    "s.user",
                    output("/usr/bin/id", &["-un"]).or_else(|_| output("/bin/id", &["-un"]))?,
                ),
                read("s.alpine", file("/etc/alpine-release")),
                read("s.kernel", file("/proc/sys/kernel/osrelease")),
            ];
            if Path::new(super::boot::CLIENT).is_file() {
                rows.push(open(Page::Boot));
            }
            if Path::new("/run/ostree-booted").exists() {
                rows.push(open(Page::Updates));
                rows.push(open(Page::Channels));
            }
            rows
        }
        Page::Language => {
            let mut rows = vec![
                row(
                    "s.syslang",
                    preferences::system_language().unwrap_or("—"),
                    choices(O::System("language"), &["en", "ru", "es"]),
                ),
                row(
                    "s.layouts",
                    layout_list().join(", "),
                    Action::Open(Page::Layouts),
                ),
                read("s.bootlayout", "US"),
            ];
            if !file(session_file).eq("console") {
                rows.push(read(
                    "s.xkb",
                    if layout_list().len() > 1 {
                        "Alt+Shift"
                    } else {
                        "US"
                    },
                ));
            }
            if fs::read_link("/proc/self/fd/0")
                .ok()
                .and_then(|p| p.to_str()?.strip_prefix("/dev/tty").map(str::to_owned))
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
            {
                let active = file("/run/alcard-active-layout");
                rows.push(row(
                    "s.activevt",
                    if active.is_empty() { "us" } else { &active },
                    Action::Select(O::System("active-layout"), layout_list()),
                ));
            }
            rows
        }
        Page::Layouts => {
            let selected = layout_list();
            let mut rows = vec![read("s.original", "US")];
            for l in ["ru", "es", "de"] {
                let enabled = selected.iter().any(|s| s == l);
                let mut next = selected.clone();
                if enabled {
                    next.retain(|s| s != l)
                } else {
                    next.push(l.to_owned())
                }
                rows.push(row(
                    "",
                    format!(
                        "{}  [{}]",
                        l.to_uppercase(),
                        if enabled { "×" } else { " " }
                    ),
                    Action::Apply(O::System("layouts"), next.join(",")),
                ));
            }
            rows
        }
        Page::Clock => {
            let ntp = on_ntp();
            vec![
                timezone_row(),
                toggle("s.ntp", ntp, O::System("ntp")),
                row(
                    "s.datetime",
                    output("/bin/date", &["+%Y-%m-%d %H:%M:%S"])?,
                    if ntp {
                        Action::Read
                    } else {
                        Action::Edit(O::System("datetime"))
                    },
                ),
            ]
        }
        Page::Network => {
            let devices = network::devices()?;
            let mut rows = vec![open(Page::Profiles)];
            if devices.iter().any(|d| d[1] == "wifi") {
                rows.push(toggle(
                    "s.radio",
                    nm(&["radio", "wifi"])? == "enabled",
                    O::Radio,
                ));
            }
            for d in devices
                .iter()
                .filter(|d| matches!(d[1].as_str(), "ethernet" | "wifi"))
            {
                rows.push(row(
                    "s.interface",
                    format!("{} · {} · {} {}", d[0], d[1], d[2], d[3]),
                    Action::Open(Page::Device(d[0].clone())),
                ));
                if d[1] == "wifi" && d[2] != "unmanaged" {
                    rows.push(row(
                        "s.nearby",
                        &d[0],
                        Action::Open(Page::Wifi(d[0].clone())),
                    ));
                }
            }
            rows
        }
        Page::Wifi(iface) => {
            wifi_rows(iface, &network::scan_fields(iface, "SSID,SECURITY,SIGNAL")?)
        }
        Page::Device(iface) => {
            let mut rows = vec![
                row(
                    "s.activate",
                    iface,
                    Action::Apply(O::ActivateDevice(iface.clone()), String::new()),
                ),
                row(
                    "s.disconnect",
                    iface,
                    Action::Confirm(O::Disconnect(iface.clone()), String::new()),
                ),
            ];
            for line in nm(&["-t", "-f", "GENERAL,IP4,IP6", "device", "show", iface])?.lines() {
                let f = network::fields(line);
                if f.len() == 2 && !f[1].is_empty() {
                    rows.push(read("", format!("{} {}", f[0], f[1])));
                }
            }
            rows
        }
        Page::Profiles => zero_or_rows(
            nm(&["-t", "-f", "UUID,NAME,TYPE", "connection", "show"])?
                .lines()
                .map(network::fields)
                .filter_map(|f| {
                    let [uuid, name, kind] = f.as_slice() else {
                        return None;
                    };
                    matches!(
                        kind.as_str(),
                        "802-11-wireless" | "802-3-ethernet" | "wifi" | "ethernet"
                    )
                    .then(|| row("", name, Action::Open(Page::Profile(uuid.clone()))))
                })
                .collect(),
        ),
        Page::Profile(uuid) => {
            let op = |field| O::Profile {
                uuid: uuid.clone(),
                field,
            };
            let props=nm(&["-t","-f","connection.id,connection.autoconnect,ipv4.method,ipv4.addresses,ipv4.gateway,ipv4.dns","connection","show","uuid",uuid])?;
            let props: std::collections::HashMap<_, _> = props
                .lines()
                .map(network::fields)
                .filter(|v| v.len() == 2)
                .map(|v| (v[0].clone(), v[1].clone()))
                .collect();
            let get = |k: &str| props.get(k).map(String::as_str).unwrap_or("");
            vec![
                read("s.profile", get("connection.id")),
                row("s.activate", "", Action::Apply(op("up"), String::new())),
                toggle("s.auto", get("connection.autoconnect") == "yes", op("auto")),
                read("s.ipmode", get("ipv4.method")),
                row("s.dhcp", "", Action::Confirm(op("dhcp"), String::new())),
                edit("s.address", get("ipv4.addresses"), op("address")),
                edit("s.gateway", get("ipv4.gateway"), op("gateway")),
                edit("s.dns", get("ipv4.dns"), op("dns")),
                row("s.forget", "", Action::Confirm(op("forget"), String::new())),
            ]
        }
        Page::Bluetooth => {
            let show = bt(&["show"])?;
            let powered = show.lines().any(|l| l.trim() == "Powered: yes");
            let mut rows = vec![toggle(
                "s.bt_power",
                powered,
                O::Bluetooth("power", String::new()),
            )];
            if powered {
                rows.push(row(
                    "s.discover",
                    "",
                    Action::Apply(O::Bluetooth("scan", String::new()), String::new()),
                ));
                let paired = bt(&["devices", "Paired"])?;
                rows.extend(bluetooth_groups(&paired, &bt(&["devices"])?));
            }
            rows
        }
        Page::BtDevice(addr) => bluetooth_device(addr, &bt(&["info", addr])?),
        Page::Appearance | Page::Power => preferences_rows(page)?,
        Page::Sound => {
            let outputs = sinks()?;
            let mut rows = Vec::new();
            if outputs.is_empty() {
                return Ok(vec![read("s.no_output", "")]);
            }
            if let Ok(volume) = output(WP, &["get-volume", SINK]) {
                if let Some(level) = volume
                    .strip_prefix("Volume: ")
                    .and_then(|v| v.split_whitespace().next())
                    .and_then(|v| v.parse::<f32>().ok())
                {
                    rows.push(edit("s.volume", (level * 100.).round(), O::Volume));
                    rows.push(toggle("s.mute", volume.contains("[MUTED]"), O::Mute));
                }
            }
            let default = output(WP, &["inspect", SINK])
                .unwrap_or_default()
                .lines()
                .next()
                .and_then(|l| l.strip_prefix("id "))
                .and_then(|s| s.split_once(','))
                .map(|(id, _)| id.to_owned());
            for (id, name) in outputs {
                let name = if default.as_deref() == Some(&id) {
                    format!("● {name}")
                } else {
                    name
                };
                rows.push(row("s.output", name, Action::Apply(O::Output, id)));
            }
            rows
        }
    })
}
fn preferences_rows(page: &Page) -> io::Result<Vec<Row>> {
    let shell = Path::new("/usr/bin/alcard-shell").is_file();
    let source = ConfigSource::from_environment(Overrides::default());
    let (prefs, error) = source.startup();
    use Operation::Preference as P;
    if page == &Page::Appearance {
        let mut rows = vec![
            row(
                "s.theme",
                prefs.theme_selection,
                Action::Select(P(None, "theme"), source.theme_names()),
            ),
            edit(
                "s.accent",
                format!("#{:06X}", prefs.theme.accent),
                P(None, "accent"),
            ),
        ];
        if shell {
            rows.push(row(
                "s.icons",
                match prefs.theme.icon_style {
                    IconStyle::Solid => "solid",
                    IconStyle::Outline => "outline",
                },
                choices(P(None, "icon_style"), &["solid", "outline"]),
            ));
        }
        return Ok(rows);
    }
    let mut rows = Vec::new();
    if let Ok(data) = output("/usr/bin/brightnessctl", &["-c", "backlight", "-m", "info"]) {
        if let Some(level) = data.split(',').nth(3) {
            rows.push(edit(
                "s.brightness",
                level.trim_end_matches('%'),
                Operation::System("brightness"),
            ));
        }
    }
    if let Ok(power) = fs::read_dir("/sys/class/power_supply") {
        for entry in power.flatten() {
            if fs::read_to_string(entry.path().join("type")).is_ok_and(|t| t.trim() == "Battery") {
                if let Ok(value) = fs::read_to_string(entry.path().join("capacity")) {
                    rows.push(read("s.charge", format!("{}%", value.trim())));
                }
            }
        }
    }
    if shell {
        if let Some(err) = error {
            rows.push(read("s.unavailable", err));
            return Ok(rows);
        }
        rows.extend([
            edit(
                "s.lock",
                prefs.idle.lock_after_seconds,
                P(Some("idle"), "lock_after_seconds"),
            ),
            edit(
                "s.screenoff",
                prefs.idle.screen_off_after_seconds,
                P(Some("idle"), "screen_off_after_seconds"),
            ),
            edit(
                "s.low",
                prefs.battery.low_percent,
                P(Some("battery"), "low_percent"),
            ),
            edit(
                "s.critical",
                prefs.battery.critical_percent,
                P(Some("battery"), "critical_percent"),
            ),
            toggle(
                "s.suspend",
                prefs.battery.suspend_on_critical,
                P(Some("battery"), "suspend_on_critical"),
            ),
        ]);
    }
    Ok(zero_or_rows(rows))
}

#[cfg(test)]
#[path = "../unit_tests/bluetooth.rs"]
mod tests;

#[cfg(test)]
#[path = "../unit_tests/wifi.rs"]
mod wifi_tests;
