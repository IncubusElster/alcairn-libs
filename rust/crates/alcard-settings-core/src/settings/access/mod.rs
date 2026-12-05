//! User-scoped Flatpak overrides, remembered decisions and document grants.
mod keyfile;
mod overrides;
mod portals;
use super::{
    flatpak::{self, InstalledRef},
    inventory::{read, row},
    Action, Operation, Row,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    Share,
    Socket,
    Device,
    Feature,
    File,
    Persist,
    SessionBus,
    SystemBus,
    A11y,
    Usb,
    Env,
    Policy,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Rule {
    kind: Kind,
    name: String,
}
impl Rule {
    fn new(kind: Kind, name: &str) -> Self {
        Self {
            kind,
            name: name.into(),
        }
    }
    fn group(&self) -> u8 {
        use Kind::*;
        match (self.kind, self.name.as_str()) {
            (Share, "network") | (Socket, "wayland" | "pulseaudio") | (Device, "dri") => 0,
            (File, _) => 1,
            (Device | Usb, _) => 2,
            (SessionBus | SystemBus | A11y, _) | (Socket, "session-bus" | "system-bus") => 3,
            _ => 6,
        }
    }
    fn options(&self) -> &'static [&'static str] {
        use Kind::*;
        match self.kind {
            File if self.name == "host:reset" => &["inherit", "block-inherited"],
            File if matches!(self.name.as_str(), "host" | "host-os" | "host-etc" | "home") => {
                &["off", "ro", "rw"]
            }
            File => &["off", "ro", "rw", "create"],
            SessionBus | SystemBus => &["none", "see", "talk", "own"],
            A11y => &["own"],
            Env => &["unset"],
            Persist => &[],
            _ => &["off", "on"],
        }
    }
    fn label(&self) -> (&'static str, String) {
        use Kind::*;
        match (self.kind, self.name.as_str()) {
            (Share, "network") => ("step.network", String::new()),
            (Socket, "wayland") => ("", "Wayland".into()),
            (Socket, "pulseaudio") => ("s.sound", String::new()),
            (Device, "dri") => ("ac.gpu", String::new()),
            (Device, "usb") => ("ac.direct_usb", String::new()),
            (Socket, "session-bus") => ("ac.full_session", String::new()),
            (Socket, "system-bus") => ("ac.full_system", String::new()),
            (Device, "all") => ("ac.all_devices", String::new()),
            (Device, "input") => ("ac.input", String::new()),
            (File, "host:reset") => ("ac.block_paths", String::new()),
            (File, "home") => ("ac.home", String::new()),
            (File, "host") => ("ac.host", String::new()),
            (File, "xdg-documents") => ("ac.docs_dir", String::new()),
            (File, "xdg-download") => ("ac.downloads", String::new()),
            (SessionBus, _) => ("ac.session_bus", self.name.clone()),
            (SystemBus, _) => ("ac.system_bus", self.name.clone()),
            (A11y, _) => ("ac.a11y_bus", self.name.clone()),
            (Usb, _) => ("", format!("USB {}", self.name)),
            (Persist, _) => ("ac.persist", self.name.clone()),
            _ => ("", self.name.clone()),
        }
    }
}
#[derive(Clone, Debug)]
pub enum Edit {
    Rule(String, Rule),
    Add(String, Kind),
    Reset(String),
    Decision {
        app: String,
        table: String,
        id: String,
    },
    Inhibit {
        app: String,
        flag: String,
    },
    Document {
        app: String,
        id: String,
    },
}
impl Edit {
    pub fn apply(&self, value: &str) -> io::Result<()> {
        match self {
            Self::Decision { app, table, id } => portals::decision(app, table, id, value),
            Self::Inhibit { app, flag } => portals::inhibit(app, flag, value),
            Self::Document { app, id } => portals::revoke(app, id),
            _ => overrides::apply(self, value),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Control {
    pub edit: Edit,
    pub current: String,
    pub options: &'static [&'static str],
    pub origin: &'static str,
    pub detail: String,
    pub reset: bool,
    pub text: bool,
}
impl Control {
    pub fn checkbox(&self) -> bool {
        self.options == ["off", "on"] || self.options == ["no", "yes"]
    }
    pub fn step(&self, forward: bool) -> Option<&'static str> {
        let n = self.options.len();
        if n == 0 {
            return None;
        }
        let i = self.options.iter().position(|o| *o == self.current);
        let next = match i {
            None if forward => 0,
            None => n - 1,
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
        };
        Some(self.options[next])
    }
}
pub const GROUPS: [&str; 7] = [
    "ac.basic",
    "ac.files",
    "ac.devices",
    "ac.bus",
    "ac.portals",
    "ac.documents",
    "ac.advanced",
];
type Rules = BTreeMap<Rule, String>;

struct Snapshot {
    effective: Rules,
    declared: Rules,
    user: Rules,
    system: Rules,
    global: Rules,
}
impl Snapshot {
    fn read(install: &InstalledRef, app: &str) -> io::Result<Self> {
        use super::services::raw_output;
        let get =
            |args: &[&str]| raw_output(flatpak::CLIENT, args).map(|text| keyfile::rules(&text));
        let mut system = Rules::new();
        if install.installation != "user" {
            system = get(&["override", "--system", "--show"])?;
            system.extend(get(&["override", "--system", "--show", app])?);
        }
        Ok(Self {
            system,
            global: get(&["override", "--user", "--show"])?,
            user: get(&["override", "--user", "--show", app])?,
            declared: keyfile::rules(&flatpak::metadata(install, false)?),
            effective: keyfile::rules(&flatpak::metadata(install, true)?),
        })
    }
    fn fill(&self, group: u8, app: &str, rows: &mut Vec<Row>) {
        use Kind::*;
        let mut rules = Vec::new();
        for (kind, names) in [
            (Share, &["network", "ipc"][..]),
            (
                Socket,
                &[
                    "wayland",
                    "pulseaudio",
                    "x11",
                    "fallback-x11",
                    "inherit-wayland-socket",
                    "ssh-auth",
                    "cups",
                    "pcsc",
                    "gpg-agent",
                    "session-bus",
                    "system-bus",
                ],
            ),
            (Device, &["dri", "input", "kvm", "shm", "usb", "all"]),
            (
                File,
                &[
                    "xdg-documents",
                    "xdg-download",
                    "xdg-pictures",
                    "xdg-music",
                    "xdg-videos",
                    "xdg-desktop",
                    "xdg-public-share",
                    "xdg-templates",
                    "home",
                    "host",
                    "host-os",
                    "host-etc",
                    "host:reset",
                ],
            ),
            (
                Feature,
                &[
                    "devel",
                    "multiarch",
                    "bluetooth",
                    "canbus",
                    "per-app-dev-shm",
                ],
            ),
        ] {
            rules.extend(names.iter().map(|n| Rule::new(kind, n)));
        }
        let extra: BTreeSet<_> = [
            &self.effective,
            &self.declared,
            &self.user,
            &self.system,
            &self.global,
        ]
        .into_iter()
        .flat_map(|m| m.keys().cloned())
        .collect();
        for rule in extra {
            if !rules.contains(&rule) {
                rules.push(rule)
            }
        }
        for rule in rules.into_iter().filter(|r| r.group() == group) {
            let personal = self.user.contains_key(&rule);
            let origin = if personal {
                "ac.personal"
            } else if self.global.contains_key(&rule) {
                "ac.global"
            } else if self.system.contains_key(&rule) {
                "ac.system"
            } else if self.declared.contains_key(&rule) {
                "ac.declared"
            } else {
                "ac.default"
            };
            let explicit = [&self.user, &self.global, &self.system, &self.declared]
                .into_iter()
                .find_map(|m| m.get(&rule));
            let default = if rule.kind == File && explicit.is_none() {
                "no-rule"
            } else if matches!(rule.kind, SessionBus | SystemBus | A11y) {
                "none"
            } else {
                "off"
            };
            let mut current = self
                .effective
                .get(&rule)
                .cloned()
                .unwrap_or_else(|| default.into());
            if rule.kind == File && rule.name == "host:reset" {
                current = if explicit.is_some() {
                    "block-inherited"
                } else {
                    "inherit"
                }
                .into();
            }
            // Some clients write accessibility policy but omit it from the
            // flattened context. Keep configured and effective state distinct.
            if rule.kind == A11y && !self.effective.contains_key(&rule) && explicit.is_some() {
                current = "unreported".into();
            }
            let (label, name) = rule.label();
            let control = Control {
                edit: Edit::Rule(app.into(), rule.clone()),
                current,
                options: rule.options(),
                origin,
                detail: rule.name.clone(),
                reset: personal,
                text: rule.kind == Env,
            };
            rows.push(row(label, name, Action::Inline(control)));
        }
        let adds: &[(Kind, &str)] = match group {
            1 => &[(File, "ac.add_file")],
            2 => &[(Usb, "ac.add_usb")],
            3 => &[
                (SessionBus, "ac.add_session"),
                (SystemBus, "ac.add_system"),
                (A11y, "ac.add_a11y"),
            ],
            6 => &[
                (Persist, "ac.add_persist"),
                (Env, "ac.add_env"),
                (Policy, "ac.add_policy"),
            ],
            _ => &[],
        };
        for &(kind, key) in adds {
            rows.push(row(
                key,
                "",
                Action::Edit(Operation::Access(Edit::Add(app.into(), kind))),
            ))
        }
    }
}

pub(super) fn rows(install: &InstalledRef, expanded: u8) -> io::Result<Vec<Row>> {
    let app = install.app_id();
    let snapshot = if expanded & 0b1001111 != 0 {
        Some(Snapshot::read(install, app))
    } else {
        None
    };
    let mut rows = Vec::new();
    for (i, key) in GROUPS.iter().enumerate() {
        let group = i as u8;
        rows.push(row(key, "", Action::Group(group)));
        if expanded & (1 << group) == 0 {
            continue;
        }
        if matches!(i, 4 | 5) {
            match portals::rows(app, i == 5) {
                Ok(items) if items.is_empty() => rows.push(read("s.none", "")),
                Ok(items) => rows.extend(items),
                Err(e) => rows.push(read("s.unavailable", e.to_string())),
            }
        } else if let Some(snapshot) = &snapshot {
            match snapshot {
                Ok(snapshot) => snapshot.fill(group, app, &mut rows),
                Err(e) => rows.push(read("s.unavailable", e.to_string())),
            };
        }
    }
    rows.push(row(
        "ac.reset_all",
        "",
        Action::Confirm(Operation::Access(Edit::Reset(app.into())), String::new()),
    ));
    Ok(rows)
}

#[cfg(test)]
#[path = "../../unit_tests/access.rs"]
mod tests;
