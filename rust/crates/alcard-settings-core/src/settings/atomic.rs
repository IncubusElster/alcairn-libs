//! Atomic updates use the installed daemon's sender authorization and transaction IDs.
use super::{Action, Operation, Row};
use alcard_l10n::{tr, Locale};
use serde_json::Value;
use std::{io, thread, time::Duration};
use zbus::{Connection, Proxy};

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
}

impl UpdateAction {
    pub fn run(
        self,
        progress: impl Fn(String, Option<u16>),
        locale: Locale,
    ) -> io::Result<&'static str> {
        let proxy = zbus::block_on(proxy()).map_err(io::Error::other)?;
        let args = match self {
            Self::Check => vec!["upgrade", "--check"],
            Self::Install => vec!["upgrade"],
            Self::InstallAndReboot => vec!["upgrade", "--reboot"],
        };
        let id: String = zbus::block_on(proxy.call("Start", &(args,))).map_err(io::Error::other)?;
        loop {
            let json: String = zbus::block_on(proxy.call("ProgressFor", &(id.as_str(),)))
                .map_err(io::Error::other)?;
            let state: Value = serde_json::from_str(&json)?;
            if let Some(exit) = state["exit"].as_i64() {
                if exit == 0 {
                    return Ok(if self == Self::Check {
                        "s.os_checked"
                    } else {
                        "s.os_ready"
                    });
                }
                if exit == 77 && self == Self::Check {
                    return Ok("s.os_current");
                }
                let output = state["output"].as_str().unwrap_or("").trim();
                return Err(io::Error::other(if output.is_empty() {
                    format!("apk-ostree ({exit})")
                } else {
                    output.lines().last().unwrap().to_owned()
                }));
            }
            let events = &state["events"];
            let phase = events["phase"].as_str();
            let transfer = &events["transfer"];
            progress(
                progress_text(locale, phase, transfer),
                delta_percent(phase, transfer),
            );
            thread::sleep(Duration::from_millis(500));
        }
    }
}

// The transport counts delta parts separately from metadata and loose objects.
fn delta_percent(phase: Option<&str>, transfer: &Value) -> Option<u16> {
    if phase != Some("Downloading system content") {
        return None;
    }
    let total = transfer["delta_parts"].as_u64()?;
    let fetched = transfer["delta_fetched"].as_u64()?;
    (total > 0 && fetched < total).then(|| (u128::from(fetched) * 100 / u128::from(total)) as u16)
}

fn progress_text(locale: Locale, phase: Option<&str>, transfer: &Value) -> String {
    let key = match phase {
        Some("Checking release metadata") => "s.os_check",
        Some("Downloading system content" | "Downloading APK packages") => "s.os_downloading",
        Some(
            "Preparing next deployment"
            | "Resolving APK packages"
            | "Composing local deployment"
            | "Publishing boot entry",
        ) => "s.os_preparing",
        _ => "s.wait",
    };
    let mut message = tr(locale, key).to_owned();
    if let Some(bytes) = transfer["bytes"].as_u64() {
        message.push_str(&format!("\n{:.1} MiB", bytes as f64 / 1048576.0));
        if let Some(total) = transfer["delta_bytes"].as_u64().filter(|n| *n > 0) {
            message.push_str(&format!(" (Δ {:.1} MiB)", total as f64 / 1048576.0));
        }
    }
    message
}

pub(super) fn rows() -> io::Result<Vec<Row>> {
    let proxy = zbus::block_on(proxy()).map_err(io::Error::other)?;
    let text: String = zbus::block_on(proxy.call("Status", &())).map_err(io::Error::other)?;
    rows_from_status(&serde_json::from_str(&text)?)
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
