//! Watch the directory entries used to resolve the active palette, including
//! their nearest existing parents before the first user theme is installed.
use crate::preferences::ConfigSource;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use std::{
    collections::HashMap, ffi::OsString, io, mem::MaybeUninit, os::fd::OwnedFd,
    os::unix::ffi::OsStrExt,
};

pub struct ThemeWatch {
    fd: OwnedFd,
    entries: HashMap<i32, Vec<OsString>>,
    source: ConfigSource,
}

impl ThemeWatch {
    pub fn new(source: &ConfigSource) -> io::Result<Self> {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        let mut watch = Self {
            fd,
            entries: HashMap::new(),
            source: source.clone(),
        };
        watch.arm();
        Ok(watch)
    }

    pub fn fd(&self) -> &OwnedFd {
        &self.fd
    }

    fn arm(&mut self) {
        let mut entries: HashMap<i32, Vec<OsString>> = HashMap::new();
        for path in self.source.watch_paths() {
            let canonical = path.canonicalize().ok();
            for target in std::iter::once(path.as_path()).chain(canonical.as_deref()) {
                let mut child = target;
                while let (Some(parent), Some(name)) = (child.parent(), child.file_name()) {
                    let flags = WatchFlags::CLOSE_WRITE
                        | WatchFlags::CREATE
                        | WatchFlags::DELETE
                        | WatchFlags::MOVE
                        | WatchFlags::DELETE_SELF
                        | WatchFlags::MOVE_SELF
                        | WatchFlags::ATTRIB;
                    if let Ok(wd) = inotify::add_watch(&self.fd, parent, flags) {
                        entries.entry(wd).or_default().push(name.to_owned());
                        break;
                    }
                    child = parent;
                }
            }
        }
        for wd in self.entries.keys().filter(|wd| !entries.contains_key(wd)) {
            let _ = inotify::remove_watch(&self.fd, *wd);
        }
        self.entries = entries;
    }

    pub fn changed(&mut self) -> bool {
        let mut buf = [MaybeUninit::uninit(); 4096];
        let mut reader = inotify::Reader::new(&self.fd, &mut buf);
        let mut changed = false;
        loop {
            match reader.next() {
                Ok(e) if !e.events().contains(ReadFlags::IGNORED) => {
                    changed |= e.wd() == -1
                        || self.entries.get(&e.wd()).is_some_and(|names| {
                            e.file_name().is_none_or(|name| {
                                names.iter().any(|n| n.as_bytes() == name.to_bytes())
                            })
                        });
                }
                Ok(_) | Err(rustix::io::Errno::INTR) => continue,
                Err(_) => break,
            }
        }
        if changed {
            self.arm();
        }
        changed
    }
}
