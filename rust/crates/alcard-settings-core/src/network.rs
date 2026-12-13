//! NetworkManager owns interfaces, DHCP, secrets and connection persistence.
use std::{
    collections::HashSet,
    io,
    process::{Command, Stdio},
};

mod activation;

pub const NMCLI: &str = "/usr/bin/nmcli";

// Hello runs as root before the first login. Ordinary Settings must never
// fall back to a system-wide profile when account lookup fails.
pub(crate) fn profile_owner() -> io::Result<Option<String>> {
    if unsafe { libc::geteuid() } == 0 {
        return Ok(None);
    }
    let id = Command::new("/usr/bin/id").arg("-un").output()?;
    let name = std::str::from_utf8(&id.stdout).unwrap_or("").trim_end();
    if !id.status.success()
        || name.is_empty()
        || name.contains(':')
        || name.chars().any(char::is_control)
    {
        return Err(io::Error::other(
            "Cannot identify NetworkManager profile owner",
        ));
    }
    Ok(Some(name.to_owned()))
}

pub fn query(args: &[&str]) -> io::Result<String> {
    let out = Command::new(NMCLI)
        .env("LC_ALL", "C")
        .args(["--colors", "no", "--wait", "10"])
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ));
    }
    String::from_utf8(out.stdout).map_err(io::Error::other)
}

/// Decode nmcli terse output, in which ':' and the escape itself are escaped.
pub fn fields(line: &str) -> Vec<String> {
    let mut result = vec![String::new()];
    let mut escaped = false;
    for c in line.chars() {
        if !escaped && c == ':' {
            result.push(String::new());
        } else if !escaped && c == '\\' {
            escaped = true;
            continue;
        } else {
            result.last_mut().unwrap().push(c);
        }
        escaped = false;
    }
    result
}

pub fn devices() -> io::Result<Vec<Vec<String>>> {
    Ok(query(&[
        "-t",
        "-f",
        "DEVICE,TYPE,STATE,CONNECTION",
        "device",
        "status",
    ])?
    .lines()
    .map(fields)
    .filter(|row| row.len() == 4)
    .collect())
}

pub fn scan_fields(iface: &str, columns: &str) -> io::Result<String> {
    let list = |rescan| {
        query(&[
            "-t", "-f", columns, "device", "wifi", "list", "ifname", iface, "--rescan", rescan,
        ])
    };
    // A console user may read the AP cache even when policy restricts active scans.
    list("yes").or_else(|err| {
        if err
            .to_string()
            .to_ascii_lowercase()
            .contains("not authorized")
            || err.to_string().to_ascii_lowercase().contains("not allowed")
        {
            list("no")
        } else {
            Err(err)
        }
    })
}

pub fn scan(iface: &str) -> io::Result<Vec<String>> {
    Ok(ranked_networks(&scan_fields(iface, "SSID,SIGNAL")?))
}

fn ranked_networks(output: &str) -> Vec<String> {
    let mut networks = Vec::new();
    for line in output.lines() {
        let fields = fields(line);
        let [ssid, strength] = fields.as_slice() else {
            continue;
        };
        if let Ok(signal) = strength.parse::<u8>() {
            if valid_ssid(ssid) && signal <= 100 {
                networks.push((std::cmp::Reverse(signal), ssid.clone()));
            }
        }
    }
    networks.sort_unstable();
    let mut seen = HashSet::new();
    networks
        .into_iter()
        .map(|(_, ssid)| ssid)
        .filter(|ssid| seen.insert(ssid.clone()))
        .collect()
}

pub fn valid_ssid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && !s.chars().any(char::is_control)
}

pub fn connect(iface: &str, ssid: &str, password: &str) -> io::Result<()> {
    connect_until(
        iface,
        ssid,
        password,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

pub fn connect_until(
    iface: &str,
    ssid: &str,
    password: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> io::Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"));
    }

    if !valid_ssid(ssid) || password.chars().any(char::is_control) || password.len() > 64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Wi-Fi credentials",
        ));
    }
    activation::connect(iface, ssid, password, cancel)
}

#[cfg(test)]
#[path = "unit_tests/network.rs"]
mod tests;
