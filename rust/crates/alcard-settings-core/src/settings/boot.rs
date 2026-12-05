// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    inventory::{read, row},
    services::output,
    Action, Operation, Row,
};
use serde_json::Value;
use std::io;
pub const CLIENT: &str = "/usr/bin/alcard-bootctl";

#[derive(Clone, Copy, Debug)]
pub enum BootAction {
    Stage,
    Trial,
    TrialAndReboot,
    Confirm,
    Cancel,
}
impl BootAction {
    pub(super) fn args(self) -> &'static [&'static str] {
        match self {
            Self::Stage => &["stage"],
            Self::Trial => &["trial"],
            Self::TrialAndReboot => &["trial", "--reboot"],
            Self::Confirm => &["confirm"],
            Self::Cancel => &["cancel"],
        }
    }
}
pub(super) fn rows() -> io::Result<Vec<Row>> {
    let status: Value = serde_json::from_str(&output(CLIENT, &["status", "--json"])?)?;
    let mut rows = vec![
        read("boot.board", status["board"].as_str().unwrap_or("—")),
        read("boot.running", status["running"].as_str().unwrap_or("—")),
    ];
    if status["board"] == "v5-lite" {
        rows.push(read("boot.direct", ""));
        return Ok(rows);
    }
    if status["board"] != "v5" {
        return Ok(rows);
    }
    rows.push(read(
        "boot.candidate",
        status["candidate"]["version"].as_str().unwrap_or("—"),
    ));
    let fat = &status["fat"];
    rows.push(read("boot.default", fat["active"].as_str().unwrap_or("—")));
    let mut add = |key, action| {
        rows.push(row(
            key,
            "",
            Action::Confirm(Operation::Boot(action), String::new()),
        ))
    };
    if fat.is_null() || fat["trial"].is_null() {
        add("boot.stage", BootAction::Stage);
    }
    if (fat.is_null() || fat["staged"] == true) && status["trial_boot"] != true {
        add("boot.trial", BootAction::Trial);
        add("boot.trial_reboot", BootAction::TrialAndReboot);
    }
    if status["trial_boot"] == true && (fat.is_null() || !fat["trial"].is_null()) {
        add("boot.confirm", BootAction::Confirm);
    }
    if fat.is_null() || !fat["trial"].is_null() {
        add("boot.cancel", BootAction::Cancel);
    }
    Ok(rows)
}
