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
                    return Ok(if self == Self::Check {
                        "s.os_checked"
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
            if self == Self::Check && stopped.is_none() {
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

// The transport counts delta parts separately from metadata and loose objects.
fn transfer_percent(phase: Option<&str>, transfer: &Value) -> Option<u16> {
    if !matches!(
        phase,
        Some("Downloading system content" | "Checking release metadata")
    ) {
        return None;
    }
    // Loose-object totals grow as OSTree discovers the tree. The adjacent
    // counter names the unit and shows the currently known denominator.
    for (done, count) in [
        ("delta_fetched", "delta_parts"),
        ("objects_fetched", "objects_requested"),
    ] {
        if let Some(total) = transfer[count].as_u64().filter(|n| *n > 0) {
            let fetched = transfer[done].as_u64()?;
            return Some((u128::from(fetched.min(total)) * 100 / u128::from(total)) as u16);
        }
    }
    None
}

fn progress_text(locale: Locale, phase: Option<&str>, transfer: &Value) -> String {
    let key = match phase {
        Some("Preparing bootloader update") => "s.os_bootloader",
        Some("Checking release metadata" | "Preparing package metadata") => "s.os_metadata",
        Some("Downloading system content") => "s.os_downloading",
        Some("Downloading APK packages") => "s.os_apks",
        Some("Refreshing APK indexes") => "s.os_indexes",
        Some("Resolving APK packages") => "s.os_solver",
        Some("Composing local deployment") => "s.os_compose",
        Some("Publishing boot entry") => "s.os_bootentry",
        Some("Preparing next deployment") => "s.os_preparing",
        _ => "s.wait",
    };
    let mut message = tr(locale, key).to_owned();
    if let Some(bytes) = transfer["bytes"].as_u64() {
        if bytes < 1048576 {
            message.push_str(&format!("\n{} KiB", bytes / 1024));
        } else {
            message.push_str(&format!("\n{:.1} MiB", bytes as f64 / 1048576.0));
        }
        if let Some(total) = transfer["delta_bytes"].as_u64().filter(|n| *n > 0) {
            message.push_str(&format!(" (Δ {:.1} MiB)", total as f64 / 1048576.0));
        }
        for (done, total, label) in [
            ("delta_fetched", "delta_parts", "s.os_parts"),
            ("objects_fetched", "objects_requested", "s.os_objects"),
        ] {
            if let Some(count) = transfer[total].as_u64().filter(|n| *n > 0) {
                message.push_str(&format!(
                    "\n{} {}/{}",
                    tr(locale, label),
                    transfer[done].as_u64().unwrap_or(0),
                    count
                ));
                break;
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

fn channel_rows(status: &Value) -> io::Result<Vec<Row>> {
    use super::inventory::{read, row};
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
    let mut rows = vec![match current {
        Some(channel) => read("s.channel_current", channel),
        None => read("s.channel_source", source_label),
    }];
    if let Some(target) = status["target"]["name"].as_str() {
        rows.insert(0, read("s.os_target", target));
    }
    if status["transaction"].is_object() {
        rows.push(read("s.os_busy", "…"));
        return Ok(rows);
    }
    for (key, channel) in [
        ("s.channel_dev", "dev"),
        ("s.channel_stable", "stable"),
        ("s.channel_series", "3.25"),
    ] {
        if current != Some(channel)
            && status["target"]["channels"]
                .as_object()
                .is_none_or(|c| c.contains_key(channel))
        {
            rows.push(row(
                key,
                channel,
                Action::Confirm(Operation::Atomic(UpdateAction::Channel), channel.into()),
            ));
        }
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
    if status["reboot_required"] == true {
        rows.push(read("s.os_next", version("default").unwrap_or("—")));
    }
    if let Some(t) = status["transaction"].as_object() {
        rows.push(read(
            "s.os_busy",
            t.get("phase").and_then(Value::as_str).unwrap_or("…"),
        ));
        return Ok(rows);
    }
    let op = |action| Operation::Atomic(action);
    rows.push(row(
        "s.os_check",
        "",
        Action::Apply(op(UpdateAction::Check), String::new()),
    ));
    if let Some(available) = status["available"]["version"].as_str() {
        rows.push(read("s.os_available", available));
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
