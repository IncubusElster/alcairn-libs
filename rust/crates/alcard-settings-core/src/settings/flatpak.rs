//! Read the installed Flatpak inventory and the invoking user's sandbox context.
use super::inventory::{read, row};
use super::services::output;
use super::{Action, Page, Row};
use std::{collections::BTreeMap, io};

pub(super) const CLIENT: &str = "/usr/bin/flatpak";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstalledRef {
    pub(super) reference: String,
    pub(super) installation: String,
}

impl InstalledRef {
    pub fn app_id(&self) -> &str {
        self.reference.split('/').next().unwrap_or_default()
    }
}

pub(super) fn apps() -> io::Result<Vec<Row>> {
    app_rows(&output(
        CLIENT,
        &["list", "--app", "--columns=ref,installation,name"],
    )?)
}

fn app_rows(list: &str) -> io::Result<Vec<Row>> {
    let mut apps = BTreeMap::new();
    for line in list.lines() {
        let mut fields = line.splitn(3, '\t');
        let reference = fields.next().unwrap_or_default();
        let installation = fields.next().unwrap_or_default();
        let name = fields.next().unwrap_or_default();
        let mut parts = reference.split('/');
        let id = parts.next().unwrap_or_default();
        if id.is_empty() || installation.is_empty() || parts.count() != 2 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "flatpak list: invalid ref or installation",
            ));
        }
        let (title, installs) = apps.entry(id).or_insert((id, Vec::new()));
        if !name.is_empty() && *title == id {
            *title = name;
        }
        installs.push(InstalledRef {
            reference: reference.into(),
            installation: installation.into(),
        });
    }
    if apps.is_empty() {
        return Ok(vec![read("s.no_flatpaks", "")]);
    }
    Ok(apps
        .into_values()
        .map(|(name, mut installs)| {
            installs.sort();
            installs.dedup();
            row("", name, Action::Open(Page::FlatpakApp(installs)))
        })
        .collect())
}

pub(super) fn details(installs: &[InstalledRef]) -> Vec<Row> {
    let mut rows = Vec::new();
    for install in installs {
        rows.push(read("", &install.reference));
        rows.push(read("s.installation", &install.installation));
        let access = Page::Access(install.clone(), 1);
        rows.push(row(access.title(), "", Action::Open(access)));
        for effective in [false, true] {
            let page = Page::FlatpakPermissions(install.clone(), effective);
            rows.push(row(page.title(), "", Action::Open(page)));
        }
    }
    rows
}

pub(super) fn permissions(install: &InstalledRef, effective: bool) -> io::Result<Vec<Row>> {
    let data = metadata(install, effective)?;
    Ok(permission_rows(&data))
}

pub(super) fn metadata(install: &InstalledRef, effective: bool) -> io::Result<String> {
    let scope = match install.installation.as_str() {
        "user" => "--user".into(),
        "system" => "--system".into(),
        name => format!("--installation={name}"),
    };
    let option = if effective {
        "--show-permissions"
    } else {
        "--show-metadata"
    };
    let reference = format!("app/{}", install.reference);
    let printed = super::services::raw_output(CLIENT, &["info", &scope, option, &reference])?;
    // flatpak info escapes the entire GKeyFile for terminal output. Decode
    // this layer before interpreting its own escaped semicolons and values.
    let mut result = String::new();
    let mut chars = printed.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        let n = match chars.next() {
            Some('\\') => {
                result.push('\\');
                continue;
            }
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            _ => return Err(io::Error::other("Invalid flatpak info escape")),
        };
        let digits: String = chars.by_ref().take(n).collect();
        let decoded = u32::from_str_radix(&digits, 16)
            .ok()
            .and_then(char::from_u32)
            .filter(|_| digits.len() == n)
            .ok_or_else(|| io::Error::other("Invalid flatpak info character"))?;
        result.push(decoded);
    }
    Ok(result)
}

// GKeyFile lists use unescaped semicolons as separators. Preserve Flatpak's
// spelling of individual values, including denied entries and escaped paths.
pub(super) fn list_items(value: &str) -> impl Iterator<Item = &str> {
    let mut escaped = false;
    value
        .split(move |c| {
            let separator = c == ';' && !escaped;
            escaped = c == '\\' && !escaped;
            separator
        })
        .filter(|s| !s.is_empty())
}

fn permission_rows(metadata: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut section = "";
    for line in metadata.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if let Some(group) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = group;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match section {
            "Context" => {
                let label = match key {
                    "shared" => "s.fp_shared",
                    "sockets" => "s.fp_sockets",
                    "devices" => "s.fp_devices",
                    "features" => "s.fp_features",
                    "filesystems" => "s.fp_files",
                    "persistent" => "s.fp_persist",
                    // Environment variable names are configuration, not grants.
                    "unset-environment" => continue,
                    _ => "",
                };
                for item in list_items(value) {
                    rows.push(if label.is_empty() {
                        read("", format!("{key}  {item}"))
                    } else {
                        read(label, item)
                    });
                }
            }
            "Session Bus Policy" | "System Bus Policy" => {
                let label = if section == "Session Bus Policy" {
                    "s.fp_session_bus"
                } else {
                    "s.fp_system_bus"
                };
                rows.push(read(label, format!("{key}  {value}")));
            }
            "USB Devices" => {
                for item in list_items(value) {
                    rows.push(read("", format!("USB {key}  {item}")));
                }
            }
            s if s.starts_with("Policy ") => rows.push(read("", format!("{s}  {key}={value}"))),
            _ => {}
        }
    }
    if rows.is_empty() {
        rows.push(read("s.no_permissions", ""));
    }
    rows
}

#[cfg(test)]
#[path = "../unit_tests/flatpak.rs"]
mod tests;
