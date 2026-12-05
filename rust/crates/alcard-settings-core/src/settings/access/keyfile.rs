//! Edit only the selected rule in a Flatpak GKeyFile. Preserve unrelated
//! settings, including extensions that this Flatpak version does not know.
use super::{Kind, Rule};
use crate::settings::flatpak::list_items;
use std::collections::BTreeMap;

fn decode(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(c @ ('\\' | ';')) => out.push(c),
            other => {
                out.push('\\');
                out.extend(other);
            }
        }
    }
    out
}

fn scalar(section: &str) -> bool {
    matches!(
        section,
        "Environment" | "Session Bus Policy" | "System Bus Policy" | "Accessibility Bus Policy"
    )
}

fn field(section: &str, key: &str, raw: &str) -> Option<(Rule, String)> {
    use Kind::*;
    if key.starts_with('#') || key.starts_with(';') {
        return None;
    }
    let decoded = decode(raw);
    let (name, value) = decoded
        .strip_prefix('!')
        .map_or((decoded.as_str(), "on"), |n| (n, "off"));
    let (kind, name, value) = match (section, key) {
        ("Context", "filesystems") => {
            let (name, mode) = ["ro", "rw", "create"]
                .iter()
                .find_map(|m| name.strip_suffix(&format!(":{m}")).map(|n| (n, *m)))
                .unwrap_or((name, "rw"));
            (File, name, if value == "off" { "off" } else { mode })
        }
        ("Context", "persistent") => (Persist, decoded.as_str(), "on"),
        ("Context", "unset-environment") => (Env, decoded.as_str(), "unset"),
        ("Context", k @ ("shared" | "sockets" | "devices" | "features")) => {
            let kind = match k {
                "shared" => Share,
                "sockets" => Socket,
                "devices" => Device,
                _ => Feature,
            };
            if let Some((n, cond)) = name.strip_prefix("if:").and_then(|v| v.split_once(':')) {
                (kind, n, cond)
            } else {
                (kind, name, value)
            }
        }
        ("Environment", _) => return Some((Rule::new(Env, key), format!("={decoded}"))),
        ("Session Bus Policy", _) => (SessionBus, key, decoded.as_str()),
        ("System Bus Policy", _) => (SystemBus, key, decoded.as_str()),
        ("Accessibility Bus Policy", _) => (A11y, key, decoded.as_str()),
        ("USB Devices", "enumerable-devices") => (Usb, decoded.as_str(), "on"),
        ("USB Devices", "hidden-devices") => (Usb, decoded.as_str(), "off"),
        (section, _) if section.starts_with("Policy ") => {
            return Some((
                Rule::new(Policy, &format!("{}.{key}={name}", &section[7..])),
                value.into(),
            ))
        }
        _ => return None,
    };
    Some((Rule::new(kind, name), value.into()))
}

fn parts<'a>(section: &str, value: &'a str) -> Vec<&'a str> {
    if scalar(section) {
        vec![value]
    } else {
        list_items(value).collect()
    }
}

pub(super) fn rules(text: &str) -> BTreeMap<Rule, String> {
    let mut result = BTreeMap::new();
    let mut section = "";
    for line in text.lines() {
        let line = line.trim_start();
        if let Some(s) = line
            .strip_prefix('[')
            .and_then(|s| s.trim_end().strip_suffix(']'))
        {
            section = s;
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        for raw in parts(section, v) {
            if let Some((rule, value)) = field(section, k.trim(), raw) {
                // Flatpak also serializes VAR= for unset variables for legacy readers.
                let prior = result.get(&rule).map(String::as_str);
                if rule.kind == Kind::Env && value == "=" && prior == Some("unset") {
                    continue;
                }
                if rule.kind == Kind::Usb && value == "on" && prior == Some("off") {
                    continue;
                }
                result.insert(rule, value);
            }
        }
    }
    result
}

type Fields = BTreeMap<String, BTreeMap<String, Vec<String>>>;

fn additions(rule: &Rule, patch: &str) -> Fields {
    let mut groups = Fields::new();
    let mut section = "";
    for line in patch.lines() {
        if let Some(s) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = s;
            continue;
        }
        if let Some((key, v)) = line.split_once('=') {
            for raw in parts(section, v) {
                if field(section, key, raw).is_some_and(|(r, _)| r == *rule) {
                    groups
                        .entry(section.into())
                        .or_default()
                        .entry(key.into())
                        .or_default()
                        .push(raw.into());
                }
            }
        }
    }
    groups
}

fn write_field(out: &mut String, section: &str, key: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    out.push_str(key);
    out.push('=');
    if scalar(section) {
        out.push_str(&values[0]);
    } else {
        for v in values {
            out.push_str(v);
            out.push(';');
        }
    }
    out.push('\n');
}

fn flush(out: &mut String, section: &str, groups: &mut Fields) {
    if let Some(keys) = groups.remove(section) {
        for (k, v) in keys {
            write_field(out, section, &k, &v);
        }
    }
}

pub(super) fn replace(text: &str, rule: &Rule, patch: &str) -> String {
    let mut groups = additions(rule, patch);
    let mut out = String::new();
    let mut section = "";
    for line in text.lines() {
        if let Some(s) = line
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        {
            flush(&mut out, section, &mut groups);
            section = s;
        } else if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let tokens = parts(section, v);
            let mut kept: Vec<_> = tokens
                .iter()
                .copied()
                .filter(|t| !field(section, k, t).is_some_and(|(r, _)| r == *rule))
                .map(str::to_owned)
                .collect();
            let new = groups.get_mut(section).and_then(|keys| keys.remove(k));
            if kept.len() != tokens.len() || new.is_some() {
                kept.extend(new.into_iter().flatten());
                write_field(&mut out, section, k, &kept);
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    flush(&mut out, section, &mut groups);
    for (s, keys) in groups {
        out.push_str(&format!("\n[{s}]\n"));
        for (k, v) in keys {
            write_field(&mut out, &s, &k, &v);
        }
    }
    out
}
