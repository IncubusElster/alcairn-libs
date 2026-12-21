//! Validated operations and the terminal authorization adapter.
use super::{
    services::{bt, network_admin, nm, output, sinks},
    Operation, SINK, WP,
};
use crate::{
    network,
    preferences::{ConfigSource, Overrides},
};
use std::{
    fs, io,
    net::{IpAddr, Ipv4Addr},
    path::Path,
    process::{Command, Stdio},
};

// Relative changes use the live sink level, including changes made in Shell
// after Settings opened. Read back the actual level without reloading all sinks.
pub fn step_volume(increase: bool) -> io::Result<u16> {
    let delta = if increase { "5%+" } else { "5%-" };
    output(WP, &["set-volume", SINK, delta, "--limit", "1.0"])?;
    super::inventory::volume().map(|(level, _)| level)
}

fn admin_command(program: &str) -> Command {
    if unsafe { libc::geteuid() } == 0 {
        return Command::new(program);
    }
    // Alpine restricts traversal of /etc/doas.d. Probe the effective account
    // policy with a harmless command, as Hello does when provisioning it.
    let has_doas = Command::new("/usr/bin/doas")
        .args(["-n", "-u", "root", "/bin/ash", "-c", "exit 0"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|r| r.status.success() || r.stderr == b"doas: Authentication required\n");
    if has_doas {
        let mut cmd = Command::new("/usr/bin/doas");
        cmd.arg(program);
        cmd
    } else {
        // User values are passed as separate positional parameters to the fixed command.
        let mut cmd = Command::new("/bin/su");
        cmd.args(["-c", r#"exec "$@""#, "--", "root", "alcard", program]);
        cmd
    }
}

impl Operation {
    fn network_args<'a>(&'a self, value: &'a str) -> io::Result<Vec<&'a str>> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "Invalid network setting");
        Ok(match self {
            Self::Radio if matches!(value, "on" | "off") => vec!["radio", "wifi", value],
            Self::ActivateDevice(iface) => vec!["device", "connect", iface],
            // Bind confirmation to the activation seen by the user, even if
            // NetworkManager has since connected this device to another profile.
            Self::Disconnect { active_path } => vec!["connection", "down", "apath", active_path],
            Self::Profile { uuid, field } => {
                let modify = |props: &[&'a str]| {
                    let mut args = vec!["connection", "modify", "uuid", uuid.as_str()];
                    args.extend_from_slice(props);
                    args
                };
                match *field {
                    "auto" => modify(&[
                        "connection.autoconnect",
                        if value == "on" { "yes" } else { "no" },
                    ]),
                    "dhcp" => modify(&[
                        "ipv4.method",
                        "auto",
                        "ipv4.addresses",
                        "",
                        "ipv4.gateway",
                        "",
                        "ipv4.dns",
                        "",
                        "ipv4.ignore-auto-dns",
                        "no",
                    ]),
                    "address" => {
                        if !value.split_once('/').is_some_and(|(ip, prefix)| {
                            ip.parse::<Ipv4Addr>().is_ok()
                                && prefix.parse::<u8>().is_ok_and(|n| n <= 32)
                        }) {
                            return Err(invalid());
                        }
                        modify(&["ipv4.addresses", value, "ipv4.method", "manual"])
                    }
                    "gateway" => {
                        if !value.is_empty() && value.parse::<Ipv4Addr>().is_err() {
                            return Err(invalid());
                        }
                        modify(&["ipv4.gateway", value])
                    }
                    "dns" => {
                        if value
                            .split([',', ' '])
                            .filter(|s| !s.is_empty())
                            .any(|s| !matches!(s.parse::<IpAddr>(), Ok(IpAddr::V4(_))))
                        {
                            return Err(invalid());
                        }
                        modify(&[
                            "ipv4.dns",
                            value,
                            "ipv4.ignore-auto-dns",
                            if value.trim().is_empty() { "no" } else { "yes" },
                        ])
                    }
                    "up" => vec!["connection", "up", "uuid", uuid],
                    "forget" => vec!["connection", "delete", "uuid", uuid],
                    _ => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        })
    }
    pub fn terminal_command(&self, value: &str) -> io::Result<Option<Command>> {
        self.authorized_command(value, admin_command, true)
    }

    /// Request authorization through the session's polkit agent.
    pub fn graphical_command(&self, value: &str) -> io::Result<Option<Command>> {
        self.authorized_command(
            value,
            |program| {
                let mut cmd = Command::new("/usr/bin/pkexec");
                cmd.args(["--disable-internal-agent", program]);
                cmd
            },
            false,
        )
    }

    fn authorized_command(
        &self,
        value: &str,
        authorize: impl Fn(&str) -> Command,
        interactive_terminal: bool,
    ) -> io::Result<Option<Command>> {
        if matches!(self, Self::Reboot) {
            let mut command = Command::new("/usr/bin/apk-ostree");
            command.args(["system-update", "--reboot-ready"]);
            return Ok(Some(command));
        }
        if let Self::Boot(action) = self {
            let mut command = authorize(super::boot::CLIENT);
            command.args(action.args());
            return Ok(Some(command));
        }
        // Display adjustment belongs to login1's active session. Never
        // offer pkexec or doas as a fallback for a denied session.
        if matches!(self, Self::System("brightness")) {
            return Ok(None);
        }
        if let Self::System(key) = self {
            let mut command = authorize("/usr/sbin/alcard-setupd");
            command.args(["--setting", key, value]);
            return Ok(Some(command));
        }
        let permissions: &[&str] = match self {
            Self::Radio => &["enable-disable-wifi"],
            // Both frontends use the scoped D-Bus agent, never an elevated nmcli prompt.
            Self::Wifi { .. } => return Ok(None),
            Self::Disconnect { .. }
            | Self::ActivateDevice(_)
            | Self::Profile { field: "up", .. } => &["network-control"],
            Self::Profile { uuid, .. } => {
                let owner = network::profile_owner()?;
                let Some(owner) = owner else { return Ok(None) };
                let acl = nm(&[
                    "--escape",
                    "no",
                    "-g",
                    "connection.permissions",
                    "connection",
                    "show",
                    "uuid",
                    uuid,
                ])?;
                if super::services::personal_profile(&acl, &owner) {
                    &["settings.modify.own"]
                } else {
                    &["settings.modify.system"]
                }
            }
            _ => return Ok(None),
        };
        if network_admin(permissions) {
            let mut command = authorize(network::NMCLI);
            command.args(["--wait", "30"]);
            if interactive_terminal {
                command.arg("--ask");
            }
            command.args(self.network_args(value)?);
            return Ok(Some(command));
        }
        Ok(None)
    }
    pub fn apply(&self, value: &str) -> io::Result<()> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "Invalid setting value");
        match self {
            Self::Preference(group, key) => {
                let v = match *key {
                    "theme" | "icon_style" | "accent" => toml_edit::Value::from(value),
                    "suspend_on_critical" => toml_edit::Value::from(value == "on"),
                    _ => toml_edit::Value::from(value.parse::<i64>().map_err(|_| invalid())?),
                };
                ConfigSource::from_environment(Overrides::default()).save(*group, key, v)?;
                reload_shell();
            }
            Self::Wifi { iface, ssid } => network::connect(iface, ssid, value)?,
            Self::Radio
            | Self::Disconnect { .. }
            | Self::ActivateDevice(_)
            | Self::Profile { .. } => {
                nm(&self.network_args(value)?)?;
            }
            Self::Bluetooth(cmd, addr) => {
                match *cmd {
                    "power" => bt(&["power", value])?,
                    "scan" => bt(&["--timeout", "8", "scan", "on"])?,
                    "connect" | "disconnect" | "remove" => bt(&[cmd, addr])?,
                    _ => return Err(invalid()),
                };
            }
            Self::Mute => {
                output(
                    WP,
                    &["set-mute", SINK, if value == "on" { "1" } else { "0" }],
                )?;
            }
            Self::Output => {
                if !sinks()?.iter().any(|(id, _)| id == value) {
                    return Err(invalid());
                }
                output(WP, &["set-default", value])?;
            }
            Self::Access(edit) => edit.apply(value)?,
            Self::Atomic(action) => {
                action.run(
                    value,
                    &std::sync::atomic::AtomicBool::new(false),
                    |_, _| {},
                    crate::preferences::system_language()
                        .and_then(alcard_l10n::Locale::from_code)
                        .unwrap_or(alcard_l10n::Locale::En),
                )?;
            }
            Self::System("brightness") => super::adjustment::set_brightness(value)?,
            Self::System(_) | Self::Boot(_) | Self::Reboot => return Err(invalid()),
        }
        Ok(())
    }
}
pub fn reload_shell() {
    // Limit reload to real Shell executables belonging to the invoking user.
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = fs::read_dir("/proc") else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            continue;
        }
        // Pin this process across the checks and signal; its numeric PID can be reused.
        let handle = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        if entry
            .metadata()
            .is_ok_and(|m| m.uid() == unsafe { libc::getuid() })
            && fs::read_link(entry.path().join("exe"))
                .is_ok_and(|p| p == Path::new("/usr/bin/alcard-shell"))
        {
            unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    handle.as_raw_fd(),
                    libc::SIGHUP,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "../unit_tests/settings.rs"]
mod tests;
