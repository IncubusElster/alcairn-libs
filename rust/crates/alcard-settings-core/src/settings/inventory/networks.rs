// SPDX-License-Identifier: GPL-3.0-or-later
use super::{nm, open, row, toggle, Action, Operation, Page, Row};
use crate::network;
use std::{collections::HashSet, io};

pub fn refresh_networks() -> io::Result<Vec<Row>> {
    list(true)
}

pub(super) fn list(rescan: bool) -> io::Result<Vec<Row>> {
    let status = || {
        network::query(&[
            "-t",
            "-f",
            "DEVICE,TYPE,STATE,CONNECTION,CON-UUID,CON-PATH",
            "device",
            "status",
        ])
    };
    let before = status()?;
    let devices: Vec<_> = before
        .lines()
        .map(network::fields)
        .filter(|d| d.len() == 6)
        .collect();
    let radio = if devices
        .iter()
        .any(|d| d[1] == "wifi" && d[2] != "unmanaged")
    {
        Some(nm(&["radio", "wifi"])? == "enabled")
    } else {
        None
    };
    let rows = overview(&devices, radio, |iface| {
        let fields = "IN-USE,SSID,SECURITY,SIGNAL";
        if rescan {
            network::scan_fields(iface, fields)
        } else {
            network::query(&[
                "-t", "-f", fields, "device", "wifi", "list", "ifname", iface, "--rescan", "no",
            ])
        }
    });
    // An active scan may take seconds. Never associate a new SSID with the
    // previous profile's UUID or activation when the device changed meanwhile.
    if rescan && radio == Some(true) && status()? != before {
        return list(false);
    }
    Ok(rows)
}

fn overview(
    devices: &[Vec<String>],
    radio: Option<bool>,
    scan: impl Fn(&str) -> io::Result<String>,
) -> Vec<Row> {
    let mut rows = vec![
        open(Page::Profiles),
        row("s.net_current", "", Action::Caption),
    ];
    let mut available = Vec::new();
    let multiple = devices
        .iter()
        .filter(|d| d.get(1).is_some_and(|t| t == "wifi"))
        .count()
        > 1;
    for d in devices {
        let [iface, kind, state, profile, uuid, active_path] = d.as_slice() else {
            continue;
        };
        if !matches!(kind.as_str(), "wifi" | "ethernet") || state == "unmanaged" {
            continue;
        }
        let wifi = kind == "wifi";
        let connected = state == "connected" || state == "connected (externally)";
        let mut current = None;
        if wifi && radio == Some(true) && state != "unavailable" {
            match scan(iface) {
                Ok(text) => {
                    let (ssid, mut nearby) = wifi_rows(iface, &text);
                    current = ssid;
                    if multiple {
                        for r in &mut nearby {
                            r.value = format!("{iface} · {}", r.value);
                        }
                    }
                    available.extend(nearby);
                }
                Err(_) => available.push(row("s.unavailable", iface, Action::Caption)),
            }
        }
        if connected {
            // The user can give the saved profile a name different from the SSID.
            let name = current.as_deref().unwrap_or(profile);
            let name = if name.is_empty() || name == "--" {
                kind
            } else {
                name
            };
            rows.push(row(
                "",
                format!("{name} · {iface}"),
                Action::Connected {
                    iface: iface.clone(),
                    uuid: uuid.clone(),
                    active_path: active_path.clone(),
                    wifi,
                },
            ));
        } else if !wifi && state == "disconnected" {
            available.push(row(
                "",
                format!("Ethernet · {iface}"),
                Action::Confirm(Operation::ActivateDevice(iface.clone()), String::new()),
            ));
        }
    }
    if rows.len() == 2 {
        rows.push(row("s.net_offline", "", Action::Caption));
    }
    rows.push(row("s.net_available", "", Action::Caption));
    if available.is_empty() {
        rows.push(row("s.net_empty", "", Action::Caption));
    }
    rows.extend(available);
    if let Some(on) = radio {
        rows.push(toggle("s.radio", on, Operation::Radio));
    }
    rows
}

fn wifi_rows(iface: &str, text: &str) -> (Option<String>, Vec<Row>) {
    let mut current = None;
    let mut entries = Vec::new();
    for line in text.lines() {
        let fields = network::fields(line);
        let [used, ssid, security, signal] = fields.as_slice() else {
            continue;
        };
        if !network::valid_ssid(ssid) {
            continue;
        }
        if used == "*" {
            current = Some(ssid.clone());
        } else if let Ok(strength @ 0..=100) = signal.parse::<u8>() {
            entries.push((std::cmp::Reverse(strength), ssid.clone(), security.clone()));
        }
    }
    entries.sort();
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for (std::cmp::Reverse(signal), ssid, security) in entries {
        if current.as_ref() == Some(&ssid) || !seen.insert(ssid.clone()) {
            continue;
        }
        let op = Operation::Wifi {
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
        rows.push(row(
            "",
            format!("{ssid} · {signal}% {security}").trim_end(),
            action,
        ));
    }
    (current, rows)
}

pub(super) fn actions(uuid: &str, wifi: bool) -> io::Result<Vec<Row>> {
    let details = network::query(&[
        "-g",
        "connection.id,connection.autoconnect",
        "--escape",
        "no",
        "connection",
        "show",
        "uuid",
        uuid,
    ])?;
    let (id, auto) = details
        .trim_end()
        .rsplit_once('\n')
        .ok_or_else(|| io::Error::other("Missing network profile"))?;
    Ok(menu(uuid, wifi, id, auto == "yes"))
}

fn menu(uuid: &str, wifi: bool, id: &str, auto: bool) -> Vec<Row> {
    let profile = |field| Operation::Profile {
        uuid: uuid.into(),
        field,
    };
    let mut rows = vec![
        row("", id, Action::Caption),
        toggle("s.auto", auto, profile("auto")),
        row(
            "s.dhcp",
            "",
            Action::Confirm(profile("dhcp"), String::new()),
        ),
    ];
    if wifi {
        rows.push(row(
            "s.forget",
            id,
            Action::Confirm(profile("forget"), String::new()),
        ));
    }
    rows
}

#[cfg(test)]
#[path = "../../unit_tests/wifi.rs"]
mod tests;
