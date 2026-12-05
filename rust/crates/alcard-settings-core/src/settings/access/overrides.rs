use super::{flatpak::CLIENT, keyfile, Edit, Kind, Rule};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
};

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn user_dir() -> io::Result<PathBuf> {
    env::var_os("FLATPAK_USER_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("XDG_DATA_HOME").map(|p| PathBuf::from(p).join("flatpak")))
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share/flatpak")))
        .filter(|p| p.is_absolute())
        .ok_or_else(|| invalid("Missing Flatpak user installation path"))
}

fn argument(rule: &Rule, value: &str) -> io::Result<String> {
    use Kind::*;
    let name = &rule.name;
    let flag = match (rule.kind, value) {
        (Share, "on") => "share",
        (Share, "off") => "unshare",
        (Socket, "on") => "socket",
        (Socket, "off") => "nosocket",
        (Device, "on") => "device",
        (Device, "off") => "nodevice",
        (Feature, "on") => "allow",
        (Feature, "off") => "disallow",
        (Usb, "on") => "usb",
        (Usb, "off") => "nousb",
        (Policy, "on") => "add-policy",
        (Policy, "off") => "remove-policy",
        (File, "block-inherited") if name == "host:reset" => "nofilesystem",
        (File, "off") => "nofilesystem",
        (File, "rw") => "filesystem",
        (File, "ro" | "create") => return Ok(format!("--filesystem={name}:{value}")),
        (SessionBus, "talk" | "see") => "talk-name",
        (SessionBus, "own") => "own-name",
        (SessionBus, "none") => "no-talk-name",
        (SystemBus, "talk" | "see") => "system-talk-name",
        (SystemBus, "own") => "system-own-name",
        (SystemBus, "none") => "system-no-talk-name",
        (A11y, "own") => "a11y-own-name",
        (Persist, "on") => "persist",
        (Env, "unset") => "unset-env",
        (Env, v) if v.starts_with('=') => return Ok(format!("--env={name}{v}")),
        _ => return Err(invalid("Unsupported Flatpak override")),
    };
    Ok(format!("--{flag}={name}"))
}
fn new_rule(kind: Kind, input: &str) -> io::Result<(Rule, String)> {
    let (name, value) = match kind {
        Kind::Env => {
            let (k, v) = input
                .split_once('=')
                .ok_or_else(|| invalid("Use NAME=value"))?;
            (k, format!("={v}"))
        }
        Kind::File => (input, "ro".into()),
        Kind::SessionBus | Kind::SystemBus => (input, "talk".into()),
        Kind::A11y => (input, "own".into()),
        _ => (input, "on".into()),
    };
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(invalid("Invalid rule name"));
    }
    Ok((Rule::new(kind, name), value))
}

fn read(path: &Path) -> io::Result<String> {
    match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(mut f) if f.metadata()?.is_file() => {
            let mut s = String::new();
            io::Read::read_to_string(&mut f, &mut s)?;
            Ok(s)
        }
        Ok(_) => Err(invalid("Invalid override file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

pub(super) fn apply(edit: &Edit, value: &str) -> io::Result<()> {
    let (app, change) = match edit {
        Edit::Add(app, kind) => (app, Some(new_rule(*kind, value)?)),
        Edit::Rule(app, rule) => (app, Some((rule.clone(), value.to_owned()))),
        Edit::Reset(app) => (app, None),
        _ => return Err(invalid("Expected static override")),
    };
    if !app.contains('.')
        || app.starts_with('.')
        || !app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(invalid("Invalid app ID"));
    }
    let dir = user_dir()?.join("overrides");
    fs::create_dir_all(&dir)?;
    let directory = fs::File::open(&dir)?;
    // Serialize Alcard editors. Read the current file under the lock so edits
    // from other rows or windows are retained.
    directory.lock()?;
    let path = dir.join(app);
    let before = read(&path)?;
    let Some((rule, value)) = change else {
        match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            res => res?,
        }
        return directory.sync_all();
    };
    let patch = if value == "inherit" {
        String::new()
    } else {
        // Delegate validation and version-specific GKeyFile escaping to the
        // installed Flatpak, using a private installation for this one rule.
        let work = tempfile::tempdir()?;
        let result = Command::new(CLIENT)
            .args(["override", "--user", &argument(&rule, &value)?, "--", app])
            .env("FLATPAK_USER_DIR", work.path())
            .env("LC_ALL", "C")
            .output()?;
        if !result.status.success() {
            return Err(invalid(String::from_utf8_lossy(&result.stderr).trim()));
        }
        let mut data = fs::read_to_string(work.path().join("overrides").join(app))?;
        // The metadata format supports "see". The CLI validates the D-Bus
        // name with --talk-name but provides no corresponding --see-name.
        if value == "see" && matches!(rule.kind, Kind::SessionBus | Kind::SystemBus) {
            data = data.replace(
                &format!("{}=talk\n", rule.name),
                &format!("{}=see\n", rule.name),
            );
        }
        if !keyfile::rules(&data).contains_key(&rule) {
            return Err(invalid("Flatpak normalized this rule to a different name"));
        }
        data
    };
    let after = keyfile::replace(&before, &rule, &patch);
    if before == after {
        return Ok(());
    }
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(after.as_bytes())?;
    file.as_file().sync_all()?;
    if read(&path)? != before {
        return Err(io::Error::other("Override changed; refresh and retry"));
    }
    file.persist(path)?;
    directory.sync_all()
}
