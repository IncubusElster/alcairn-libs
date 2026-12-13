// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};
use zip::{write::SimpleFileOptions, ZipWriter};

pub struct Batch {
    pub(crate) items: Vec<Item>,
    _tmp: Option<tempfile::TempDir>,
}
impl Batch {
    pub fn total(&self) -> u64 {
        self.items.iter().map(|i| i.len).sum()
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(Item::name)
    }
}
pub(crate) struct Item {
    pub path: PathBuf,
    pub len: u64,
    stamp: (u64, u64, i64, i64),
}
impl Item {
    fn new(path: PathBuf) -> Result<Self, Error> {
        let m = fs::symlink_metadata(&path)?;
        if !m.is_file() || path.to_str().is_none() || !path.is_absolute() {
            return Err(Error::Invalid);
        }
        Ok(Self {
            path,
            len: m.len(),
            stamp: (m.dev(), m.ino(), m.mtime(), m.mtime_nsec()),
        })
    }
    pub fn name(&self) -> &str {
        self.path.file_name().unwrap().to_str().unwrap()
    }
    pub fn check(&self) -> Result<(), Error> {
        let now = Self::new(self.path.clone())?;
        if (now.stamp, now.len) != (self.stamp, self.len) {
            return Err(Error::Changed);
        }
        Ok(())
    }
}
fn check_space(dir: &Path, needed: u64) -> Result<(), Error> {
    let v = rustix::fs::statvfs(dir).map_err(|_| Error::Io)?;
    if v.f_bavail.saturating_mul(v.f_frsize) < needed {
        return Err(Error::Space);
    }
    Ok(())
}
fn archive(root: &Path, dir: &Path, cancel: &AtomicBool) -> Result<Item, Error> {
    let parent = root.parent().ok_or(Error::Invalid)?;
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    let mut needed = 4096u64;
    while let Some(path) = pending.pop() {
        check(cancel)?;
        let m = fs::symlink_metadata(&path)?;
        let name = path
            .strip_prefix(parent)
            .map_err(|_| Error::Invalid)?
            .to_str()
            .ok_or(Error::Invalid)?
            .to_owned();
        if name.contains(['\\', ':']) || name.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        needed = needed.saturating_add(256 + 2 * name.len() as u64);
        let file = if m.is_dir() {
            if path == dir || files.len() >= 65534 {
                return Err(Error::Invalid);
            }
            for entry in fs::read_dir(&path)? {
                check(cancel)?;
                pending.push(entry?.path());
                if pending.len() + files.len() > 65534 {
                    return Err(Error::Invalid);
                }
            }
            None
        } else {
            let source = Item::new(path)?;
            needed = needed.saturating_add(source.len);
            Some(source)
        };
        files.push((name, file));
    }
    check_space(dir, needed)?;
    let path = dir.join(format!(
        "{}.zip",
        root.file_name().unwrap().to_str().ok_or(Error::Invalid)?
    ));
    let mut zip = ZipWriter::new(File::create_new(&path)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut buf = vec![0u8; 65536];
    for (name, item) in files {
        check(cancel)?;
        let Some(item) = item else {
            zip.add_directory(name, options).map_err(|_| Error::Io)?;
            continue;
        };
        item.check()?;
        let mut src = File::options()
            .read(true)
            .custom_flags(
                (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32,
            )
            .open(&item.path)?;
        let meta = src.metadata()?;
        if (meta.dev(), meta.ino()) != (item.stamp.0, item.stamp.1) {
            return Err(Error::Changed);
        }
        zip.start_file(name, options.large_file(item.len >= u32::MAX as u64))
            .map_err(|_| Error::Io)?;
        let mut left = item.len;
        while left > 0 {
            check(cancel)?;
            let len = left.min(buf.len() as u64) as usize;
            src.read_exact(&mut buf[..len])?;
            zip.write_all(&buf[..len])?;
            left -= len as u64;
        }
        item.check()?;
    }
    zip.finish().map_err(|_| Error::Io)?.sync_all()?;
    Item::new(path)
}
/// Prepare every attachment before asking for final consent. The batch owns
/// the private ZIP directory, including during retries.
pub fn prepare(paths: Vec<PathBuf>, cache: &Path, cancel: &AtomicBool) -> Result<Batch, Error> {
    if paths.is_empty() {
        return Err(Error::Invalid);
    }
    let mut batch = Batch {
        items: vec![],
        _tmp: None,
    };
    let mut total = 0u64;
    for path in paths {
        check(cancel)?;
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || path
                .to_str()
                .is_none_or(|s| s.chars().any(char::is_control))
        {
            return Err(Error::Invalid);
        }
        let item = if fs::symlink_metadata(&path)?.is_dir() {
            if batch._tmp.is_none() {
                fs::create_dir_all(cache)?;
                batch._tmp = Some(
                    tempfile::Builder::new()
                        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
                        .prefix("alcard-share-")
                        .tempdir_in(cache)?,
                );
            }
            archive(&path, batch._tmp.as_ref().unwrap().path(), cancel)?
        } else {
            Item::new(path)?
        };
        total = total.checked_add(item.len).ok_or(Error::Space)?;
        batch.items.push(item);
    }
    Ok(batch)
}
