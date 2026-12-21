//! Atomic updates use the installed daemon's sender authorization and transaction IDs.
use super::{Action, Operation, Row};
use alcard_l10n::{tr, Locale};
use serde_json::Value;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use zbus::{Connection, Proxy};

/// The optional factory target is available before networking or D-Bus is up.
pub fn factory_target() -> Option<String> {
    let data = std::fs::read("/usr/lib/apk-ostree/target.json").ok()?;
    let target: Value = serde_json::from_slice(&data).ok()?;
    let name = target["name"].as_str()?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return None;
    }
    Some(name.to_owned())
}

const NAME: &str = "org.alcard.ApkOstree1";

async fn proxy() -> zbus::Result<Proxy<'static>> {
    Proxy::new_owned(
        Connection::system().await?,
        NAME,
        "/org/alcard/ApkOstree1",
        NAME,
    )
    .await
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAction {
    Check,
    Install,
    InstallAndReboot,
    Channel,
    Finalize,
    CancelStage,
    Transport,
    History,
    Release,
}

impl UpdateAction {
    pub fn run(
        self,
        value: &str,
        cancelled: &AtomicBool,
        progress: impl Fn(String, Option<u16>),
        locale: Locale,
    ) -> io::Result<&'static str> {
        let proxy = zbus::block_on(proxy()).map_err(io::Error::other)?;
        let channel = format!("--channel={value}");
        let args = match self {
            Self::Finalize => vec!["finalize-deployment", value, "--allow-unlocked"],
            Self::CancelStage => vec!["cancel", value],
            Self::Transport => vec!["rebase", "--disallow-downgrade", value],
            Self::History => vec!["system-update", "--releases"],
            Self::Release => vec!["deploy", value],
            Self::Channel => vec!["system-update", &channel],
            Self::Check => vec!["system-update", "--check"],
            Self::Install => vec!["system-update"],
            Self::InstallAndReboot => vec!["system-update", "--reboot"],
        };
        let id: String = zbus::block_on(proxy.call("Start", &(args,))).map_err(io::Error::other)?;
        let mut stopped = None;
        let mut last_activity = Instant::now();
        let mut previous = None;
        loop {
            let json: String = zbus::block_on(proxy.call("ProgressFor", &(id.as_str(),)))
                .map_err(io::Error::other)?;
            let state: Value = serde_json::from_str(&json)?;
            if let Some(exit) = state["exit"].as_i64() {
                if stopped == Some("s.cancelled") {
                    return Ok("s.cancelled");
                }
                if let Some(reason) = stopped {
                    return Err(io::Error::other(tr(locale, reason)));
                }
                if exit == 0 {
                    return Ok(if matches!(self, Self::CancelStage | Self::History) {
                        "action.done"
                    } else if self == Self::Check {
                        "s.os_checked"
                    } else if self == Self::InstallAndReboot {
                        "s.os_rebooting"
                    } else {
                        "s.os_ready"
                    });
                }
                if exit == 77 && self == Self::Check {
                    return Ok(if boot_update_available() {
                        "s.os_checked"
                    } else {
                        "s.os_current"
                    });
                }
                let output = state["output"].as_str().unwrap_or("").trim();
                if self == Self::Channel && output.contains("No such branch") {
                    return Err(io::Error::other(tr(locale, "s.channel_empty")));
                }
                if output.contains("Operation too slow")
                    || output.contains("Timeout was reached")
                    || output.contains("timed out")
                {
                    return Err(io::Error::other(tr(locale, "s.os_stalled")));
                }
                return Err(io::Error::other(if output.is_empty() {
                    format!("apk-ostree ({exit})")
                } else {
                    output.lines().last().unwrap().to_owned()
                }));
            }
            let events = &state["events"];
            let phase = events["phase"].as_str();
            let transfer = &events["transfer"];
            if matches!(
                self,
                Self::Check
                    | Self::History
                    | Self::Release
                    | Self::Install
                    | Self::InstallAndReboot
                    | Self::Channel
                    | Self::Transport
            ) && stopped.is_none()
            {
                let activity = (
                    phase.map(str::to_owned),
                    events["task"]["mode"].as_str().map(str::to_owned),
                    transfer["bytes"].as_u64(),
                    transfer["metadata_scanned"].as_u64(),
                    transfer["objects_fetched"].as_u64(),
                );
                if previous.as_ref() != Some(&activity) {
                    last_activity = Instant::now();
                    previous = Some(activity);
                }
                let reason = if cancelled.load(Ordering::Acquire) {
                    Some("s.cancelled")
                } else if phase == Some("Checking release metadata")
                    && events["task"]["running"] == true
                    && last_activity.elapsed() >= Duration::from_secs(90)
                {
                    Some("s.os_stalled")
                } else {
                    None
                };
                if reason.is_some() {
                    let _: () = zbus::block_on(proxy.call("Cancel", &(id.as_str(),)))
                        .map_err(io::Error::other)?;
                    stopped = reason;
                }
            }
            progress(
                progress_text(locale, phase, transfer),
                transfer_percent(phase, transfer),
            );
            thread::sleep(Duration::from_millis(500));
        }
    }
}

// Only compare counters measured in the same units. Loose-object discovery
// keeps changing its denominator and offers no total for the download.
fn transfer_percent(phase: Option<&str>, transfer: &Value) -> Option<u16> {
    if !matches!(
        phase,
        Some("Checking release metadata" | "Downloading system content")
    ) {
        return None;
    }
    let (done, total) = if let Some(total) = transfer["total_bytes"].as_u64().filter(|n| *n > 0) {
        (transfer["bytes"].as_u64()?, total)
    } else if phase == Some("Downloading system content") {
        (
            transfer["delta_fetched"].as_u64()?,
            transfer["delta_parts"].as_u64().filter(|n| *n > 0)?,
        )
    } else {
        return None;
    };
    Some((u128::from(done.min(total)) * 100 / u128::from(total)) as u16)
}

fn progress_text(locale: Locale, phase: Option<&str>, transfer: &Value) -> String {
    let key = match phase {
        Some("Preparing bootloader update" | "Publishing boot entry") => "s.os_bootfiles",
        Some("Rebooting") => "s.os_rebooting",
        Some("Verifying system image") => "s.os_verifying",
        Some("Checking release metadata") => "s.os_metadata",
        Some("Downloading system content" | "Downloading APK packages") => "s.os_downloading",
        Some("Refreshing APK indexes") => "s.os_indexes",
        Some(
            "Resolving APK packages"
            | "Preparing package metadata"
            | "Composing local deployment"
            | "Preparing next deployment",
        ) => "s.os_preparing",
        _ => "s.wait",
    };
    let mut message = tr(locale, key).to_string();
    if matches!(key, "s.os_metadata" | "s.os_downloading") {
        if let Some(bytes) = transfer["bytes"].as_u64() {
            let size = |bytes: u64| {
                if bytes < 1024 {
                    format!("{bytes} B")
                } else if bytes < 1048576 {
                    format!("{} KiB", bytes / 1024)
                } else {
                    format!("{:.1} MiB", bytes as f64 / 1048576.0)
                }
            };
            message.push_str(&format!(
                "\n{} {}",
                tr(locale, "s.os_received"),
                size(bytes)
            ));
            if let Some(total) = transfer["total_bytes"].as_u64().filter(|n| *n > 0) {
                message.push_str(&format!(" / {}", size(total)));
            } else if key == "s.os_downloading"
                && transfer["delta_parts"].as_u64().is_some_and(|n| n > 0)
            {
                message.push_str(&format!(
                    "\n{} {}/{}",
                    tr(locale, "s.os_parts"),
                    transfer["delta_fetched"].as_u64().unwrap_or(0),
                    transfer["delta_parts"]
                ));
            }
        }
    }
    message
}

fn status() -> io::Result<Value> {
    let proxy = zbus::block_on(proxy()).map_err(io::Error::other)?;
    let text: String = zbus::block_on(proxy.call("Status", &())).map_err(io::Error::other)?;
    Ok(serde_json::from_str(&text)?)
}

pub(super) fn channels() -> io::Result<Vec<Row>> {
    channel_rows(&status()?)
}

fn busy(status: &Value) -> bool {
    status["transaction"].is_object()
        || matches!(status["state"].as_str(), Some("busy" | "unknown"))
}

fn pending(status: &Value) -> Option<&Value> {
    if status["prepared"].is_object() {
        Some(&status["prepared"])
    } else {
        status["deployments"]
            .as_array()?
            .iter()
            .find(|d| d["staged"] == true)
    }
}

fn channel_rows(status: &Value) -> io::Result<Vec<Row>> {
    use super::inventory::row;
    let deployment = status["deployments"]
        .as_array()
        .and_then(|items| items.iter().find(|d| d["default"] == true))
        .ok_or_else(|| io::Error::other("Missing default deployment"))?;
    let origin = deployment["origin"].as_str().unwrap_or("—");
    let current = status["channel"].as_str().or_else(|| {
        origin
            .split_once(":releases/v5/channels/")
            .and_then(|(_, s)| s.split_once('/'))
            .map(|(channel, _)| channel)
    });
    let source_label = if origin.starts_with("factory:") {
        "factory"
    } else {
        origin
            .split_once(":releases/v5/alpine-")
            .and_then(|(_, rest)| rest.split_once('/'))
            .map(|(series, _)| series)
            .unwrap_or(origin)
    };
    let mut rows = vec![
        row(
            "s.os_target",
            status["target"]["name"].as_str().unwrap_or("—"),
            Action::Caption,
        ),
        row(
            "s.version",
            deployment["version"].as_str().unwrap_or("—"),
            Action::Caption,
        ),
        row(
            if current.is_some() {
                "s.channel_current"
            } else {
                "s.channel_source"
            },
            current.unwrap_or(source_label),
            Action::Caption,
        ),
    ];
    if status["recovery_required"] == true || status["state"] == "recovery-required" {
        rows.push(row("s.os_recovery", "", Action::Caption));
        return Ok(rows);
    }
    if busy(status) || pending(status).is_some() {
        rows.push(row("s.os_busy", "…", Action::Caption));
        return Ok(rows);
    }
    if let Some(channel) = current {
        let entry = &status["target"]["channels"][channel];
        if let (Some(remote), Some(branch), Some(image)) = (
            status["target"]["remote"].as_str(),
            entry["branch"].as_str(),
            entry["image"].as_str(),
        ) {
            let native = format!("{remote}:{branch}");
            let registry = format!("{native}@{image}");
            let oci = origin == registry;
            if oci || origin == native {
                rows.push(row(
                    "s.os_transport",
                    if oci { "OSTree" } else { "OCI" },
                    Action::Confirm(
                        Operation::Atomic(UpdateAction::Transport),
                        if oci { native } else { registry },
                    ),
                ));
            }
            if oci {
                rows.push(row(
                    "s.os_history",
                    "",
                    Action::Apply(Operation::Atomic(UpdateAction::History), String::new()),
                ));
                if let Some(releases) = status["releases"].as_array() {
                    for item in releases {
                        if let Some(v) = item["version"].as_str().filter(|v| {
                            v.len() <= 64
                                && v.as_bytes().first().is_some_and(u8::is_ascii_digit)
                                && v.bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                        }) {
                            if deployment["version"] != v {
                                rows.push(row(
                                    "s.os_release",
                                    v,
                                    Action::Confirm(
                                        Operation::Atomic(UpdateAction::Release),
                                        v.into(),
                                    ),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut channels: Vec<&str> = match status["target"]["channels"].as_object() {
        Some(declared) => declared.keys().map(String::as_str).collect(),
        None => vec!["dev", "stable", "3.25"],
    };
    channels.sort_by_key(|name| match *name {
        "dev" => 0,
        "stable" => 1,
        _ => 2,
    });
    for channel in channels.into_iter().filter(|name| Some(*name) != current) {
        let key = match channel {
            "dev" => "s.channel_dev",
            "stable" => "s.channel_stable",
            _ => "s.channel_series",
        };
        rows.push(row(
            key,
            channel,
            Action::Confirm(Operation::Atomic(UpdateAction::Channel), channel.into()),
        ));
    }
    Ok(rows)
}

pub(super) fn rows() -> io::Result<Vec<Row>> {
    let mut status = status()?;
    status["boot_update"] = Value::Bool(boot_update_available());
    rows_from_status(&status)
}

fn boot_update_available() -> bool {
    super::services::output(super::boot::CLIENT, &["status", "--json"])
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|boot| {
            boot["fat"]["update_available"] == true && boot["fat"]["trial"].is_null()
        })
}

fn package_changes(changes: &Value, same_base: bool, layers: &[Value]) -> Vec<Row> {
    let Some(changes) = changes.as_object() else {
        return Vec::new();
    };
    changes
        .iter()
        .filter_map(|(name, versions)| {
            // A combined update also contains changes from the OS image.
            if !same_base && !layers.iter().any(|n| n == name) {
                return None;
            }
            fn version(v: &Value) -> Option<&str> {
                v["version"]
                    .as_str()
                    .or_else(|| v.as_str()?.split_whitespace().next())
            }
            let old = version(versions.get(0)?);
            let new = version(versions.get(1)?);
            (versions[0] != versions[1]).then(|| {
                super::inventory::read(
                    "",
                    format!("{name}  {} → {}", old.unwrap_or("—"), new.unwrap_or("—")),
                )
            })
        })
        .collect()
}

fn rows_from_status(status: &Value) -> io::Result<Vec<Row>> {
    use super::inventory::{read, row};
    let deployments = status["deployments"]
        .as_array()
        .ok_or_else(|| io::Error::other("Missing OSTree deployments"))?;
    let version = |flag: &str| {
        deployments
            .iter()
            .find(|d| d[flag] == true)
            .and_then(|d| d["version"].as_str())
    };
    let mut rows = vec![read("s.os_booted", version("booted").unwrap_or("—"))];
    if let Some(name) = status["target"]["name"].as_str() {
        rows.push(read("s.os_target", name));
    }
    if let Some(next) = pending(status) {
        rows.push(read("s.os_next", next["version"].as_str().unwrap_or("—")));
    } else if status["reboot_required"] == true {
        rows.push(read("s.os_next", version("default").unwrap_or("—")));
    }
    if status["recovery_required"] == true || status["state"] == "recovery-required" {
        rows.push(read("s.os_recovery", ""));
        for msg in status["recovery_diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            rows.push(read("", msg));
        }
        return Ok(rows);
    }
    if busy(status) {
        rows.push(read(
            "s.os_busy",
            status["transaction"]["phase"].as_str().unwrap_or("…"),
        ));
        return Ok(rows);
    }
    if pending(status).is_some() {
        if let Some(commit) = status["prepared"]["commit"]
            .as_str()
            .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            for (key, action) in [
                ("s.os_finalize", UpdateAction::Finalize),
                ("s.os_cancel_stage", UpdateAction::CancelStage),
            ] {
                rows.push(row(
                    key,
                    "",
                    Action::Confirm(Operation::Atomic(action), commit.into()),
                ));
            }
        }
        return Ok(rows);
    }
    let op = |action| Operation::Atomic(action);
    rows.push(row(
        "s.os_check",
        "",
        Action::Apply(op(UpdateAction::Check), String::new()),
    ));
    if let Some(version) = status["available"]["version"].as_str() {
        let default = deployments.iter().find(|d| d["default"] == true);
        let base = default
            .and_then(|d| d["base_digest"].as_str())
            .and_then(|digest| digest.strip_prefix("sha256:"));
        let available = &status["available"];
        let same_base = base.is_some() && base == available["checksum"].as_str();
        if !same_base {
            rows.push(read("s.os_available", version));
        }
        let layers = default
            .and_then(|d| d["packages"].as_array())
            .map(Vec::as_slice)
            .unwrap_or_default();
        if let Some(message) = available["layer_error"].as_str() {
            rows.push(read("s.os_layer_error", message));
        }
        let changes = available
            .get("package_details")
            .unwrap_or(&available["packages"]);
        let packages = package_changes(changes, same_base, layers);
        if !packages.is_empty() {
            rows.push(row("s.os_apk_changes", "", Action::Caption));
            rows.extend(packages);
        }
    }
    if status["boot_update"] == true {
        rows.push(read("s.os_bootloader", ""));
    }
    if status["available"]["version"].is_string()
        || status["boot_update"] == true
        || status["reboot_required"] == true
    {
        for (key, action) in [
            ("s.os_later", UpdateAction::Install),
            ("s.os_reboot", UpdateAction::InstallAndReboot),
        ] {
            rows.push(row(key, "", Action::Confirm(op(action), String::new())));
        }
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "../unit_tests/atomic.rs"]
mod tests;
